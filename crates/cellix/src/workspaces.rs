//! Several folders in one Cellix, each a workspace with its own files, agents and sessions,
//! and a bar along the bottom to move between them. Over them all, when it's asked for, the
//! layer that shows what covers many of them (`crate::above`): every workspace, All projects
//! and Notifications. With sessions held by hosts and tabs
//! kept on disk, this does for work over SSH what a multiplexer did: close the laptop, and
//! the next Cellix on the machine finds everything as it was.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

mod machine_state;

use crate::measures::{LINE_AIR, STATUS_ITEM_GAP};
use cellix_input::{Command, Event, Key, KeyEvent, MouseEvent, MouseKind};
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};

use crate::above::{Card, Hit as LayerHit, Layer, Shown, Tab};
use crate::app::{TileState, WorkspaceRequest};
use crate::client::Space;
use crate::inbox::{Listed, Notifier};
use crate::theme::Theme;

/// The bar's size, relative to the interface font, as the status bar's.
const BAR_SIZE: u8 = 90;
/// Room inside a tile, in cells: before its mark, between its parts, and at its end.
const PAD: f32 = 1.5;
const GAP: f32 = 0.7;
/// Between a tile's name and what it says.
const WORD_GAP: f32 = 0.8;
/// Between one tile's chip and the next.
const BETWEEN: f32 = 2.0;
/// Kept on every tile for its close button, so tiles don't move as it comes and goes.
const CLOSE: f32 = 3.0;
const MARK: f32 = 1.0;
/// How far before the mark's room a spinner or dot starts, in cells: it's wider than the
/// room, and stands centred on it.
const MARK_LEAD: f32 = 0.15;
/// How far a chip stands in from the top and bottom of its row where the row has no room to
/// spare: three quarters of a row tall. At two thirds, the tails of words of 12 pt stood on
/// its lower edge. On a row with room it's the foot's one chip height (`FOOT_CHIP`).
const CHIP_INSET: f32 = 0.12;
/// How far the bar's chips and words are raised in their row on the pixel tiers, so 8 px of
/// air are left under them at the window's edge, and none crosses into the row above, whose
/// picture is made apart from this one's.
pub const BAR_LIFT: f32 = 0.12;
/// How much further the bar's words and icons are raised than its chips, in rows: a pixel
/// and a half.
/// Words stand with their capitals in the middle of their row, so their tails reach further
/// down than their heads reach up; raised, a tail has 2 px inside its chip and a head 3.
const WORD_LIFT: f32 = 0.045;
/// As a percentage of a row, about 9 pixels.
const CHIP_RADIUS: u8 = 26;
/// Columns the status bar keeps for its own words where the workspaces lead its row: what
/// it gives a message, and a branch before it. With fewer than that left between the
/// workspaces and the machine's name, or fewer than its words take at their fullest
/// (`App::status_full_room`), the bar has a row to itself under the status bar.
const STATUS_ROOM: f32 = 72.0;
/// Between the button that opens a workspace and what the status bar says after it, where
/// the two share a row. A rule stands in the middle of it.
const AFTER: f32 = 2.0;
/// The button that opens another folder beside this one, and what its tip says.
/// How far the status bar's words are lowered in their row, and the workspaces raised in
/// theirs, where the foot is the two of them on rows with room, in rows. The rows stand
/// evenly apart, but what's drawn in the status bar is 30 px of its 50 and a chip is 37, so
/// there were 7 to 9 px more between the two than over the first or under the second.
const PAIR: (f32, f32) = (0.04, 0.06);
const NEW_WORKSPACE: &str = "New Workspace";
/// The first screen's buttons: the way out, beside the one that opens the picked workspace.
const QUIT: &str = "Quit";
const OPEN: &str = "Open";
const NEW_WORKSPACE_TIP: &str = "Open another folder beside this one";
/// The tip's size, relative to the interface font.
const TIP_SIZE: u8 = 85;

/// One folder's workspace: its app, here or in its server, and the socket agents reach it on.
pub struct Workspace {
    pub space: Space,
    pub server: Option<cellix_agent::Server>,
}

/// A workspace whose folder another Cellix opened since, and so took its agents, says so once,
/// and takes them back once that one has closed.
fn follow_agents(workspace: &mut Workspace) -> bool {
    // A workspace held by its server: the server follows its own folder.
    let Some(app) = workspace.space.as_local_mut() else {
        return false;
    };
    // The folder's broker gone, ended or from a program an upgrade took away: this window
    // attaches again, to one started afresh, so its agents reach it and what it asks of
    // their team, such as a catch-up, starts. Tried at each look till one answers.
    #[cfg(unix)]
    if let Some(server) = &mut workspace.server
        && server.attached()
        && !app.view.desktop
        && server.broker_gone()
    {
        let root = app.workspace.root().to_path_buf();
        let launch = || crate::broker::launch(&root);
        if server.attach_again(app.agents_may_start(), launch).is_err() {
            return false;
        }
        if let Some(words) = server.words() {
            app.attach_team(words);
        }
        app.agents_elsewhere = false;
        return true;
    }
    // Attached to the folder's broker, which says which window is in front: this one is again
    // once the other leaves it, with nothing to take back.
    if let Some(server) = &workspace.server
        && server.attached()
    {
        let lost = server.lost();
        if lost == app.agents_elsewhere {
            return false;
        }
        app.agents_elsewhere = lost;
        app.say(if lost {
            "Another Cellix opened this folder, so its agents reach that one"
        } else {
            "The other Cellix on this folder closed, so its agents reach this one again"
        });
        return true;
    }
    if !workspace
        .server
        .as_ref()
        .is_some_and(cellix_agent::Server::lost)
    {
        return false;
    }
    let root = app.workspace.root().to_path_buf();
    if let Ok(server) = cellix_agent::start(&root, app.comments.clone()) {
        workspace.server = Some(server);
        app.agents_elsewhere = false;
        app.say("The other Cellix on this folder closed, so its agents reach this one again");
        return true;
    }
    if app.agents_elsewhere {
        return false;
    }
    app.agents_elsewhere = true;
    app.say("Another Cellix opened this folder, so its agents reach that one");
    true
}

/// Makes the workspace for a folder at a size, ready to show: in the terminal that means
/// its socket, its look, and what it left running or unsaved last time.
pub type Starter = Box<dyn FnMut(PathBuf, (u16, u16)) -> Workspace>;

/// What a click in the bar lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarHit {
    Tile(usize),
    Close(usize),
    New,
    ResumeAll,
}

/// A tile's place in the bar, in cells.
struct Span {
    start: f32,
    end: f32,
}

/// An Allow or Deny as the layer drew it, for its clock (#172).
#[derive(Clone, Debug, PartialEq, Eq)]
struct AnswerButton {
    row: crate::above::Row,
    answer: crate::above::Answering,
    rect: Rect,
    link: u64,
}

pub struct Workspaces {
    pub list: Vec<Workspace>,
    pub active: usize,
    layout_top: usize,
    size: (u16, u16),
    hover: Option<(u16, u16)>,
    /// Whether the bar's last move was on what a press there acts on: a tile, New Workspace
    /// or Resume.
    pointed: bool,
    /// Quitting goes through each workspace in turn, so each asks about its own work. It
    /// holds the folder of the one asked last.
    quitting: Option<PathBuf>,
    /// Why a workspace that has gone couldn't put the comments into the file another program waits
    /// on, with the comments: the run ends with it.
    pub unwritten: std::io::Result<()>,
    /// A workspace being closed from its tile, by its folder, while it asks what to do.
    closing: Option<PathBuf>,
    pub quit: bool,
    /// Cellix started away from any project, with work running: what's running is offered
    /// first, to pick from.
    pub choosing: bool,
    /// Set when another workspace came to the front, so the whole screen is sent again.
    switched: bool,
    /// Whether the bar shows at all: not when Cellix is only editing a file for another
    /// program, as for a commit message.
    pub bar: bool,
    machine: String,
    machine_state: machine_state::LayerState,
    /// With what the question offered to end.
    job_stop: Option<(PathBuf, PathBuf, crate::machine::ProcId, u64)>,
    /// The stops that are under way, till it's said what came of each: only one can still send,
    /// and the one before it may be looking at how those it asked are.
    stoppings: Vec<(crate::machine::Stopping, Stopped)>,
    /// How many were asked for, in the order of the answers.
    stops_begun: u64,
    /// What came of each, kept after its note is gone: one that's told of late mustn't bring back
    /// what a later one settled.
    stops_told: Vec<StopTold>,
    /// Those that any of them proved to have ended.
    stops_ended: std::collections::HashSet<crate::machine::ProcId>,
    /// Run right before a workspace that goes keeps what it must, which can take long.
    #[cfg(test)]
    at_finish: Option<Box<dyn FnMut()>>,
    /// Reads this machine while Machine is up. None in tests, whose machine is whatever they
    /// run on, and where what's shown is made up.
    watch: Option<crate::machine::Watch>,
    /// How often Machine has come up: which opening its readings are for.
    openings: u64,
    start: Starter,
    /// Whether the terminal says Cellix is the window in front. Without word from it, it is.
    focused: bool,
    /// The terminal has said it came back to the front, so it can be waited for (`used`).
    says_back: bool,
    notifier: Notifier,
    /// Notifications for the terminal to show, as title and body, waiting to be written.
    pub notifications: Vec<(String, String)>,
    /// A session on screen printed, and something out of sight changed, since the loop asked.
    printed: bool,
    behind: bool,
    /// When the workspaces' sockets were last looked at, for one another Cellix took.
    agents_look: Instant,
    /// The layer above every workspace, while it's up.
    pub layer: Option<Layer>,
    /// This window's draws, and the layer's rows as each showed them: a press on a row acts on
    /// the row the person saw there (`crate::rows_shown`, claude-5 for 0.39.2).
    layer_draws: std::cell::RefCell<crate::rows_shown::Draws>,
    /// The layer's draw presented while input waited, as `Space::hold` keeps a workspace's.
    layer_held: Option<u64>,
    /// The workspace in front, by its folder, on the screen since a write whose acknowledgement
    /// is held: its rows are seen from when that goes (`acknowledge_held`).
    seen_held: Option<PathBuf>,
    /// Where each lead's chevron was last drawn in the agents layout's list, with its
    /// workspace's place and its row's id.
    folds: std::cell::RefCell<Vec<(Rect, usize, String)>>,
    layer_rows: std::cell::RefCell<crate::rows_shown::RowsShown<crate::above::Line>>,
    /// Each Allow and Deny the layer last drew.
    answer_drawn: std::cell::RefCell<Vec<AnswerButton>>,
    /// Where the layer last drew the Stop of its question, and which asking that was; and
    /// since when the window has shown it there.
    stop_drawn: std::cell::Cell<Option<(Rect, u64)>>,
    stop_shown: crate::shown::Shown<(Rect, u64)>,
    /// Stops asked about so far.
    asks: u64,
    /// What came of the last row's answer pressed here, where it didn't answer, shown in the
    /// layer while it's up, whichever workspace answered (codex-106 on 6aaa16f3, 6 and 7).
    answer_note: Option<&'static str>,
    /// Each Allow and Deny presented, and since when it stood seen, as a dialog's time is
    /// kept (`Shown`, #138): known by its row and what it was drawn from, where it stood and
    /// the link its workspace is on, so one that came, moved or changed starts again (#172;
    /// codex-106).
    answer_buttons: Vec<(AnswerButton, crate::shown::Shown<()>)>,
}

/// How often a workspace whose folder another Cellix took looks to take it back.
const AGENTS_LOOK: std::time::Duration = std::time::Duration::from_secs(3);
/// How often the layer reads again what's kept on the machine, while it's up.
const MACHINE_LOOK: std::time::Duration = std::time::Duration::from_secs(5);
#[cfg(test)]
thread_local! {
    /// How often this thread has read what Workspaces' cards are of.
    static CARD_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// Rows a notch of the wheel moves the layer.
const LAYER_WHEEL: isize = 3;

enum LayoutRow {
    Workspaces,
    Workspace(usize),
    Divider,
    Agents,
    Group(usize),
    /// An agent of a workspace, and how deep it stands: a helper one under its agent.
    Agent(usize, Box<crate::agents::Row>, RailLine),
}

/// How an agent's row stands in the agents layout's list: the lines it hangs from, step by
/// step and whether each goes on (`agents::threads`), and how many a folded lead has under it.
#[derive(Clone, Debug, Default)]
pub(crate) struct RailLine {
    pub goes: Vec<bool>,
    pub folded: Option<usize>,
}

impl RailLine {
    /// The rows of a list `rail` columns wide, in its order, each as it's shown.
    pub(crate) fn of(rows: &[crate::agents::Row], rail: u16) -> Vec<(crate::agents::Row, Self)> {
        use crate::agents::{all_under, as_shown, ordered, steps_in, threads};
        let order = ordered(rows);
        let steps: Vec<u8> = (order.iter())
            .map(|(_, depth)| steps_in(*depth, rail))
            .collect();
        (order.iter().enumerate())
            .map(|(at, (row, _))| {
                let folded = (row.family.folded == Some(true)).then(|| all_under(row, rows).len());
                let goes = threads(&steps, at);
                (as_shown(row, rows), Self { goes, folded })
            })
            .collect()
    }
}

impl LayoutRow {
    fn target(&self) -> Option<(usize, Option<String>)> {
        match self {
            Self::Workspace(i) => Some((*i, None)),
            Self::Agent(i, a, _) => Some((*i, Some(a.session.clone()))),
            _ => None,
        }
    }
}

/// What the screen just written shows (`Workspaces::presented_frame`): the layer's draw, and
/// the frame, or a local one's draw, of the workspace in front, as (workspace, number).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presented {
    pub(crate) layer: u64,
    pub(crate) workspace: Option<(usize, u64)>,
}

/// What the question said of a job that's being stopped, for the words on what came of it.
struct Stopped {
    words: String,
    folder: PathBuf,
    /// The job: its top, and the session that has it.
    job: (crate::machine::ProcId, PathBuf),
    /// Which stop it is, of all the window was asked for: a later one has a higher number.
    nth: u64,
    /// Whether docker or podman is in it, whose containers aren't processes of the job.
    containers: bool,
}

impl Stopped {
    fn of(asked: &crate::above::machine_page::Asked) -> Self {
        let runs = |name: &String| ["docker", "podman"].contains(&name.as_str());
        Self {
            words: asked.words.clone(),
            folder: asked.folder.clone(),
            job: (asked.id, asked.socket.clone()),
            nth: 0,
            containers: asked.ends.names.iter().any(runs),
        }
    }
}

/// What came of one stop, by all that's known since.
struct StopTold {
    of: Stopped,
    came: crate::machine::Came,
    since: Instant,
    occurrence: u64,
    /// It's in Notifications no more: the person dismissed it, or it sent nothing and another said
    /// more as both were known.
    dropped: bool,
}

impl StopTold {
    /// Whether anything was sent, or may have been.
    fn sent(&self) -> bool {
        !matches!(self.came, crate::machine::Came::Nothing(_))
    }

    fn plain(&self) -> bool {
        self.came.plain(self.of.containers)
    }

    /// Whether `other` was asked for later, of the same job.
    fn before(&self, other: &Self) -> bool {
        other.of.job == self.of.job && other.of.nth > self.of.nth
    }

    /// Whether `later`, of the same job, says all that this one has to say. Where both sent, it
    /// has to know of each process this one left open, and of containers.
    fn settled_by(&self, later: &Self) -> bool {
        match (self.sent(), later.sent()) {
            (true, true) => {
                let containers = later.of.containers || !self.of.containers;
                containers && later.came.covers(&self.came)
            }
            (true, false) => false,
            (false, _) => true,
        }
    }

    fn key(&self) -> String {
        let (id, socket) = &self.of.job;
        let (begins, nth) = (cellix_wire::InboxItem::STOP, self.of.nth);
        format!(
            "{begins}{}:{}:{nth}:{}",
            id.pid,
            id.started,
            socket.display()
        )
    }

    fn title(&self) -> String {
        let place = cellix_components::machine_page::name_of(&self.of.folder);
        self.came.title(&self.of.words, &place)
    }

    fn listed(&self, front: Option<&Path>) -> Listed {
        Listed {
            root: self.of.folder.clone(),
            place: cellix_components::machine_page::name_of(&self.of.folder),
            here: front == Some(self.of.folder.as_path()),
            answerable: false,
            asked: Default::default(),
            item: crate::inbox::Waiting {
                kind: crate::inbox::Kind::Finished,
                key: self.key(),
                title: self.title(),
                detail: self.came.detail(self.of.containers),
                since: self.since,
                target: crate::inbox::Target::Session(String::new()),
                occurrence: self.occurrence,
            },
        }
    }
}

impl Workspaces {
    pub fn new(size: (u16, u16), machine: String, start: Starter) -> Self {
        Self {
            list: Vec::new(),
            active: 0,
            layout_top: 0,
            size,
            hover: None,
            pointed: false,
            quitting: None,
            unwritten: Ok(()),
            closing: None,
            quit: false,
            choosing: false,
            switched: false,
            bar: true,
            machine,
            machine_state: Default::default(),
            job_stop: None,
            stoppings: Vec::new(),
            stops_begun: 0,
            stops_told: Vec::new(),
            stops_ended: Default::default(),
            #[cfg(test)]
            at_finish: None,
            watch: None,
            openings: 0,
            start,
            focused: true,
            says_back: false,
            notifier: Notifier::default(),
            notifications: Vec::new(),
            printed: false,
            behind: false,
            agents_look: Instant::now(),
            layer: None,
            layer_draws: std::cell::RefCell::default(),
            layer_held: None,
            seen_held: None,
            folds: std::cell::RefCell::default(),
            layer_rows: std::cell::RefCell::default(),
            answer_drawn: std::cell::RefCell::default(),
            stop_drawn: std::cell::Cell::default(),
            stop_shown: Default::default(),
            asks: 0,
            answer_note: None,
            answer_buttons: Vec::new(),
        }
    }

    /// The terminal said Cellix came to the front, or went behind another window.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        // Behind another window, no row of any workspace or the layer stands its time, from
        // now (#185); back, the one seen does from the frame that shows it.
        if !focused {
            self.show_seen(false);
        }
        // Behind another window, a caret stays shown and nothing wakes for its blink; and
        // what the screen shows isn't seen, however long it stands there: a dialog's time
        // starts again once it's back in front (Codex's review of bde23a36, 1).
        for workspace in &mut self.list {
            workspace.space.set_window_focused(focused);
            if !focused {
                workspace.space.unseen();
            }
        }
        if !focused {
            self.answer_buttons.clear();
            self.stop_shown.unseen();
        }
        // Back in front, what wasn't told yet can be seen.
        if focused {
            self.notifier.clear();
        }
    }

    /// Gives rows their time only where the person can see them: the workspace in front, under
    /// no layer or chooser, or the layer itself when it's up, with the terminal in front; every
    /// other's can't be seen from now (#185, codex-106 3). A cover counts at once; `uncover`
    /// shows the one seen again, as a frame of it is presented after a real return (`used`,
    /// codex-106 4).
    fn show_seen(&mut self, uncover: bool) {
        let shown = self.focused && !self.choosing;
        let front = (shown && self.layer.is_none()).then_some(self.active);
        let now = self.press_clock().0;
        if shown && self.layer.is_some() {
            if uncover {
                self.layer_draws.borrow_mut().uncover(now);
            }
        } else {
            self.layer_draws.borrow_mut().cover(now);
        }
        for (index, workspace) in self.list.iter_mut().enumerate() {
            if Some(index) == front {
                if uncover {
                    workspace.space.rows_seen();
                }
            } else {
                workspace.space.rows_unseen();
            }
        }
    }

    /// The terminal said it's in front again.
    pub(crate) fn came_back(&mut self) {
        self.says_back = true;
        self.set_focused(true);
    }

    /// Input came though the terminal last said it isn't in front. A press takes the window to
    /// the front, whatever the terminal says. A key or a paste does only where the terminal
    /// has never said it came back, as one that tells of leaving alone: elsewhere it can be a
    /// program's, as `tmux send-keys` to a pane nobody looks at, and a dialog there must not
    /// come to stand seen (claude-dstate on batch 13).
    pub(crate) fn used(&mut self, pressed: bool) {
        if !self.focused && (pressed || !self.says_back) {
            self.set_focused(true);
        }
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Whether the bar shows: always, so there's somewhere to open another folder, except over
    /// the first screen.
    pub fn shows_bar(&self) -> bool {
        self.bar && !self.list.is_empty() && !self.choosing && !self.space().agents_layout()
    }

    /// How wide the button that opens a workspace is: with its words where the bar has a
    /// row to itself, and its mark alone where the workspaces lead the status bar's.
    fn new_width(&self, words: bool) -> f32 {
        let said = if words {
            self.room(GAP) + self.text_width(NEW_WORKSPACE)
        } else {
            0.0
        };
        self.room(PAD) + self.room(MARK) + said + self.room(PAD)
    }

    /// Reserve the same rounded left edge that Resume uses when there is no
    /// room for the machine name. Both drawing and hit testing use this width.
    fn new_label_fits(&self, start: f32) -> bool {
        if self.one_bar() {
            return false;
        }
        let edge = f32::from(self.size.0) - 1.0;
        let limit = self.resume_label().map_or(edge, |label| {
            (edge - self.resume_width(&label)).floor() - BETWEEN
        });
        start + self.new_width(true) <= limit
    }

    /// Where the New Workspace button goes, and where it ends.
    fn new_button(&self) -> (f32, f32) {
        let start = self.spans().1;
        (start, start + self.new_width(self.new_label_fits(start)))
    }

    /// Whether there's one bar at the foot: the workspaces lead the status bar's own row, the
    /// branch and what was last done follow them, and the machine's name stands before the
    /// bell. That's wherever both fit: the status bar keeps a message's room, and the room its
    /// words take at their fullest, a server's wait and a file's details, as they're drawn. A
    /// window too narrow, or with too many workspaces, keeps the bar a row of its own under
    /// the status bar. With the 72 columns alone, tiles narrower once agents outside Cellix
    /// weren't counted gave the bar the row, and "Spaces: 4" went while a server fetched.
    fn one_bar(&self) -> bool {
        if !self.shows_bar() {
            return false;
        }
        let lead = self.spans().1 + self.new_width(false) + AFTER;
        // The machine's name and Resume, as `shared` takes them from the status bar, and
        // after the bell the button that quits. Resume wasn't counted, and took the room the
        // file's details had.
        let quit = f32::from(crate::app::quit_room(self.size));
        let resume = self
            .resume_label()
            .map_or(0.0, |label| self.resume_width(&label) + 1.5);
        let tail = self.text_width(&self.machine) + 2.0 + resume + quit;
        let full = f32::from(self.space().status_full_room());
        f32::from(self.size.0) - lead - tail >= STATUS_ROOM.max(full)
    }

    /// The columns of the status bar's row the bar has, where they share one: at its start,
    /// and before the bell.
    fn shared(&self) -> (u16, u16) {
        if !self.one_bar() {
            return (0, 0);
        }
        let lead = (self.new_button().1 + AFTER).ceil() as u16;
        let machine = self
            .machine_x()
            .map_or(0.0, |_| self.text_width(&self.machine) + 2.0);
        let resume = self
            .resume_label()
            .map_or(0.0, |label| self.resume_width(&label) + 1.5);
        (lead, (machine + resume).ceil() as u16)
    }

    /// Tells each app what of its status bar's row the bar has.
    fn share_row(&self) {
        let room = if self.shows_bar() {
            self.shared()
        } else {
            (0, 0)
        };
        let own = self.shows_bar() && !self.one_bar();
        for workspace in &self.list {
            workspace.space.set_status_room(room);
            workspace.space.set_bar_row(own);
        }
    }

    /// Tells each workspace what of its status bar's row the bar has, and whether the layer
    /// is up over it and on which tab.
    fn tell_chrome(&self) {
        self.share_row();
        let tab = self.layer.as_ref().map(|layer| layer.tab);
        for (index, workspace) in self.list.iter().enumerate() {
            let shown = tab.filter(|_| index == self.active);
            workspace.space.set_above(shown);
        }
    }

    /// Whether a place on the bar's row is the bar's: all of it where the bar has the row,
    /// and where it shares the status bar's, the workspaces at its start and Resume.
    fn bar_owns(&self, mouse: &MouseEvent) -> bool {
        !self.one_bar() || mouse.x < self.shared().0 || self.bar_hit(mouse).is_some()
    }

    /// The size each app has: the window, less the bar's row when it has one of its own.
    fn app_size(&self) -> (u16, u16) {
        let bar = u16::from(self.shows_bar() && !self.one_bar());
        (self.size.0, self.size.1.saturating_sub(bar))
    }

    /// The workspace in front.
    pub fn space(&self) -> &Space {
        &self.list[self.active].space
    }

    pub fn space_mut(&mut self) -> &mut Space {
        &mut self.list[self.active].space
    }

    /// The terminal has written to the screen what `draw` drew: the workspace in front
    /// acknowledges the frames it shows.
    #[cfg(test)]
    pub fn presented(&mut self) {
        let frame = self.presented_frame();
        self.acknowledge(frame);
        self.no_input_waiting();
    }

    /// The screen just drawn was written to the terminal, and a local workspace and the layer
    /// say it's shown: what `presented` does, for a test that only looks.
    #[cfg(test)]
    pub(crate) fn written(&self) {
        let now = self.press_clock().0;
        let mut layer = self.layer_draws.borrow_mut();
        let number = layer.number();
        layer.shown(number, now);
        drop(layer);
        if let Some(app) = self.space().as_local() {
            app.presented(app.draw_number());
        }
    }

    /// A scroll is moving over the workspace in front, so its rows stand neither where they
    /// were nor where they were last drawn: of a local one, none is seen till it's presented
    /// whole (`presented_frame`). A remote one's server isn't told: that would cost it a whole
    /// frame a scroll.
    pub(crate) fn scrolling_over(&mut self) {
        if let Some(app) = self.space_mut().as_local_mut() {
            app.rows_unseen();
        }
    }

    /// What the screen just written shows, to acknowledge: the layer's draw, and the frame of
    /// the workspace in front, as (workspace, frame). None of a remote one where a layer covers
    /// it, whose frames show nothing till it's put away and the workspace written again
    /// (Codex's final recheck, 4); a local one's draw then has nothing of it, and is shown so.
    pub fn presented_frame(&mut self) -> Presented {
        self.present_answer_buttons();
        // What can't be seen can't be from now; what can is only once every key that was
        // waiting has been taken. A press on the workspace shown before was taken by the one
        // switched to, whose own earlier frame had a button there (codex-review on
        // ada17e45f, 7).
        self.show_seen(false);
        self.seen_held = Some(self.space().root().to_path_buf());
        // A dialog stands seen only on the workspace the screen shows, uncovered, with the
        // terminal in front: the others' time starts again once they're shown (Codex's
        // recheck of 0163907a; review of bde23a36, 1).
        let front = (!self.choosing && self.layer.is_none()).then_some(self.active);
        let seen = front.filter(|_| self.focused);
        for (index, workspace) in self.list.iter_mut().enumerate() {
            if Some(index) != seen {
                workspace.space.unseen();
            }
        }
        let (active, layer) = (self.active, self.layer_draws.borrow().number());
        let under = self.layer.is_some() && !self.choosing && self.space().as_local().is_some();
        let space = self.space_mut();
        if seen.is_some() {
            space.shown_now();
        }
        let workspace = (front.is_some() || under)
            .then(|| space.take_unacked())
            .flatten()
            .map(|seq| (active, seq));
        Presented { layer, workspace }
    }

    /// The input about to be dispatched was read from the system at `at`, or, with none,
    /// just now: an answer it makes goes by how long its dialog had stood then, not when it's
    /// sent (Codex's review of bde23a36, 2; #138).
    pub fn reading(&mut self, at: Option<Instant>) {
        for workspace in &mut self.list {
            workspace.space.reading(at);
        }
        for (_, shown) in &mut self.answer_buttons {
            shown.reading(at);
        }
        self.stop_shown.reading(at);
    }

    /// Whether a dialog of any workspace is timed now: only then does the loop ask the
    /// terminal its size before input acts (claude-5 on #138, g).
    pub fn timing(&self) -> bool {
        self.list.iter().any(|w| w.space.timing())
            || !self.answer_buttons.is_empty()
            || self.stop_shown.timing()
    }

    /// A look for input after the last presentation found none waiting: what that
    /// presentation showed stands seen from now, so input typed before it, read late because
    /// the loop was held up writing, never counts its time (claude-5 on #138, f).
    pub fn no_input_waiting(&mut self) {
        let now = Instant::now();
        for workspace in &mut self.list {
            workspace.space.quiet(now);
        }
        // The press clock, as the press reads it.
        let now = self.press_clock().0;
        for (_, shown) in &mut self.answer_buttons {
            shown.quiet(now);
        }
        self.stop_shown.quiet(now);
    }

    /// The screen just written shows what the layer last drew: the Allow and Deny it drew
    /// stand presented, those that stood the same keeping their time; behind another window,
    /// or with nothing of the layer in view, none stands.
    fn present_answer_buttons(&mut self) {
        let drawn = self.answer_drawn.borrow().clone();
        if self.layer.is_none() || self.choosing || !self.focused {
            self.answer_buttons.clear();
            self.stop_shown.unseen();
            return;
        }
        self.stop_shown.presented(self.stop_drawn.get());
        let mut was = std::mem::take(&mut self.answer_buttons);
        for button in drawn {
            let mut shown = (was.iter().position(|(b, _)| *b == button))
                .map(|at| was.swap_remove(at).1)
                .unwrap_or_default();
            shown.presented(Some(()));
            self.answer_buttons.push((button, shown));
        }
    }

    /// The terminal said it changed size in a read the loop hadn't sized for: what each
    /// workspace showed of a dialog may stand elsewhere now, so its time starts again, and a
    /// press in the same read answers nothing that loses work (Codex's recheck of 0163907a).
    pub fn resized(&mut self) {
        for workspace in &mut self.list {
            workspace.space.unseen();
        }
        self.answer_buttons.clear();
        self.stop_shown.unseen();
    }

    /// The window changed with a button down: what's being dragged is let go of, in whichever
    /// workspace had the press, though another may be in front by now.
    pub fn let_go_of_drags(&mut self) {
        for workspace in &mut self.list {
            workspace.space.let_go_of_drags();
        }
    }

    /// Acknowledges what `presented_frame` gave: from now it's what presses and keys answer.
    #[cfg(test)]
    pub fn acknowledge(&mut self, shown: Presented) {
        self.hold(shown);
        self.acknowledge_held();
    }

    /// Keeps what `presented_frame` gave till every key that was waiting has been taken
    /// (`acknowledge_held`): they were pressed on the screen before it, and one look at the
    /// input may end with more to read (codex-review on 91b07d51c, 3). Each workspace keeps its
    /// own, so a repaint of the window's, with no new frame of a workspace, or of another's,
    /// takes nothing from it: a server that never hears of its frames sends no more
    /// (codex-review on b5b3bd992, 3).
    pub fn hold(&mut self, shown: Presented) {
        self.layer_held = self.layer_held.max(Some(shown.layer));
        if let Some((index, seq)) = shown.workspace
            && let Some(workspace) = self.list.get_mut(index)
        {
            workspace.space.hold(seq);
        }
    }

    /// Acknowledges all that's held: nothing that was waiting is left.
    pub fn acknowledge_held(&mut self) {
        // Not one switched to since, which no write has shown; and none is left once a quit read
        // with the rest has taken the last.
        let front = self.list.get(self.active).map(|w| w.space.root());
        if (self.seen_held.take()).is_some_and(|root| front == Some(root.as_path())) {
            self.show_seen(true);
        }
        if let Some(layer) = self.layer_held.take() {
            let now = self.press_clock().0;
            self.layer_draws.borrow_mut().shown(layer, now);
        }
        for workspace in &mut self.list {
            workspace.space.acknowledge_held();
        }
    }

    /// The `App` of the workspace in front, which is local in tests.
    #[cfg(test)]
    pub fn app(&self) -> &crate::app::App {
        self.space().as_local().expect("a local workspace")
    }

    #[cfg(test)]
    pub fn app_mut(&mut self) -> &mut crate::app::App {
        self.space_mut().as_local_mut().expect("a local workspace")
    }

    /// Opens `root` as a workspace, or finds it open, and gives its place in the list.
    pub fn open(&mut self, root: PathBuf) -> usize {
        if let Some(index) = self.list.iter().position(|w| w.space.root() == root) {
            return index;
        }
        // Made to about the size it has once it's in the list, and fitted to it after: with
        // one more workspace the bar may need a row of its own.
        let bar = u16::from(self.bar && !self.choosing);
        let size = (self.size.0, self.size.1.saturating_sub(bar));
        // Noted as open from now, and not only as Cellix leaves: a dropped connection, a
        // kill or a power cut never gets that far, and the next Cellix then offered only what
        // had something running. Tests run on whatever machine they're on, whose own list
        // this is.
        if self.bar && !cfg!(test) {
            crate::hold::remember_open(&root);
        }
        let mut workspace = (self.start)(root, size);
        workspace.space.set_window_focused(self.focused);
        workspace.space.timed_by_window();
        self.list.push(workspace);
        self.fit();
        self.list.len() - 1
    }

    /// Opens each folder that was an open workspace or has work running on this machine and
    /// that no other Cellix has open, behind the ones already here. One with only something
    /// stopped in it stays closed, as it was left.
    pub fn open_running(&mut self) {
        for (root, activity) in crate::hold::projects_with_activity() {
            if activity.reopens() && !open_elsewhere(&root) {
                self.open(root);
            }
        }
    }

    /// Brings workspace `index` to the front.
    pub fn switch(&mut self, index: usize) {
        if index < self.list.len() && index != self.active {
            if self.machine_state.attached() {
                self.openings += 1;
            }
            self.active = index;
            self.switched = true;
        }
    }

    /// Whether the front workspace changed since last asked, so all of it must be sent.
    pub fn take_switched(&mut self) -> bool {
        std::mem::take(&mut self.switched)
    }

    /// Send a new font and the grid that fits it together. Sending the
    /// new cell with the old grid first resized live PTYs twice, and
    /// measuring the status bar with the old cell could cost another row.
    pub(crate) fn resize_display(
        &mut self,
        measure: Rc<dyn Measure>,
        mut display: cellix_wire::Display,
    ) {
        self.size = (display.cols, display.rows);
        for workspace in &mut self.list {
            workspace.space.set_measure(measure.clone());
        }
        (display.cols, display.rows) = self.app_size();
        for workspace in &mut self.list {
            if let Space::Remote(remote) = &mut workspace.space {
                remote.set_display(display.clone());
            }
        }
        self.fit();
        self.share_row();
        // A font or row height may shrink the grid with no resize of the window.
        self.keep_unless_stop_shows();
    }

    /// Gives every app the size it has now. Says whether any changed.
    fn fit(&mut self) -> bool {
        let (width, height) = self.app_size();
        let mut changed = false;
        for workspace in &mut self.list {
            if workspace.space.size() != (width, height) {
                workspace.space.handle(Event::Resize(width, height));
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn desktop_projects(&mut self, open: bool) {
        if self.list.len() != 1 || !self.space().desktop() || self.choosing {
            return;
        }
        if open && !self.space().overlay_is_open() && !self.space().asking() {
            self.show_tab(Tab::Projects);
        } else if !open && self.layer.as_ref().is_some_and(|l| l.tab == Tab::Projects) {
            self.layer = None;
        }
    }

    pub(crate) fn request_desktop_quit(&mut self, keep: bool) -> bool {
        if self.list.len() != 1
            || self.choosing
            || self.layer.is_some()
            || !self.space_mut().request_desktop_quit(keep)
        {
            return false;
        }
        self.settle();
        true
    }

    /// The pointer's shape for what's under it: on the bar, which takes the moves there, a
    /// hand over what a press acts on and the arrow between, as over the status bar's own
    /// items; elsewhere the workspace in front's.
    pub fn pointer(&self) -> &'static str {
        match self.hover {
            Some((_, y)) if !self.choosing && self.on_bar(y) => {
                if self.pointed {
                    "pointer"
                } else {
                    "default"
                }
            }
            _ => self.space().pointer(),
        }
    }

    pub fn handle(&mut self, event: Event) {
        self.dispatch(event);
    }

    /// Whether the window itself needs a frame for this input. When all it
    /// did was forward input, the next frame comes from the workspace.
    pub(crate) fn dispatch(&mut self, event: Event) -> bool {
        // Once the last workspace has quit there's no app to hand anything to: what came in
        // the same read as the quit, as a click's release after the press that quit, goes
        // nowhere. It went to the app in front, which was gone, and Cellix panicked.
        if self.list.is_empty() {
            return true;
        }
        self.space_mut().before_input(&event);
        if !self.choosing
            && self.layer.is_none()
            && self.space().agents_layout()
            && !self.space().overlay_is_open()
            && let Event::Mouse(m) = &event
            && m.x < self.space().agents_rail()
            && matches!(
                m.kind,
                MouseKind::Left | MouseKind::ScrollUp | MouseKind::ScrollDown
            )
        {
            if m.kind != MouseKind::Left {
                let max = self
                    .layout_rows()
                    .len()
                    .saturating_sub(self.size.1.saturating_sub(1) as usize);
                self.layout_top = self
                    .layout_top
                    .saturating_add_signed(if m.kind == MouseKind::ScrollDown {
                        3
                    } else {
                        -3
                    })
                    .min(max);
                return true;
            }
            if !self.space().desktop() && m.y == 0 && m.x >= self.space().agents_rail() - 5 {
                self.space_mut().run(Command::OpenWorkspace);
                self.settle();
            } else if let Some((index, id)) = {
                let folds = self.folds.borrow();
                let on = folds.iter().find(|(cells, ..)| cells.contains(m.x, m.y));
                on.map(|(_, index, id)| (*index, id.clone()))
            } {
                // A lead's chevron folds its helpers away, whichever workspace is in front.
                if let Some(entry) = self.list.get_mut(index) {
                    entry.space.fold_agent(&id);
                }
            } else if let Some((index, agent)) = self
                .visible_layout_rows()
                .get(m.y as usize)
                .and_then(LayoutRow::target)
            {
                self.switch(index);
                if let Some(id) = agent {
                    self.space_mut().look_at_agent(&id)
                }
            }
            return true;
        }
        // An app can't see the others. It's told how many there are, for the commands that
        // move between them.
        let count = self.list.len();
        if let Some(front) = self.list.get_mut(self.active) {
            front.space.set_workspaces(count);
        }
        // What a workspace says in the bar changes its width, and with it whether the bar
        // fits in the status bar's row.
        self.fit();
        self.share_row();
        // The last row is drawn down into the window's bottom padding, and a click there
        // counts rows past the grid. It's on that row all the same.
        let event = match event {
            Event::Mouse(mut mouse) => {
                mouse.y = mouse.y.min(self.size.1.saturating_sub(1));
                Event::Mouse(mouse)
            }
            event => event,
        };
        let mut local = true;
        match event {
            Event::Resize(width, height) => {
                self.size = (width, height);
                self.machine_state.cancel_down();
                self.fit();
                self.share_row();
                self.keep_unless_stop_shows();
            }
            Event::Tick => {
                for workspace in &mut self.list {
                    workspace.space.handle(Event::Tick);
                }
            }
            Event::Mouse(mouse) if self.choosing => self.choose_mouse(mouse),
            Event::Mouse(mouse) if self.layer.is_some() => self.layer_mouse(mouse),
            Event::Mouse(mouse) if self.on_bar(mouse.y) && self.bar_owns(&mouse) => {
                self.bar_mouse(mouse)
            }
            Event::Mouse(mouse) => {
                // Leaving the bar, nothing there stays lit.
                local = self.hover.is_some() || !self.space().waiting_for_echo();
                self.hover = None;
                self.space_mut().handle(Event::Mouse(mouse));
            }
            Event::Key(key) if self.choosing => self.choose_key(key),
            Event::Key(key) if self.layer.is_some() => self.layer_key(key),
            _ if self.choosing => {}
            event => {
                local = !self.space().waiting_for_echo();
                self.space_mut().handle(event);
            }
        }
        let view = |w: &Self| (w.shown(), w.list.len(), w.layer.is_some());
        let was = view(self);
        self.settle();
        if !self.list.is_empty() {
            local |= self.fit();
        }
        local || was != view(self)
    }

    /// What the tick can change on screen in every workspace, as one number: the bar shows
    /// each of them. See `App::tick_mark`.
    pub fn tick_mark(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut mark = std::collections::hash_map::DefaultHasher::new();
        (self.active, self.list.len(), self.choosing).hash(&mut mark);
        if let Some(layer) = &self.layer {
            (layer.tab, layer.machine.len()).hash(&mut mark);
            let page = &layer.machine_page;
            (page.readings, page.failed().is_some()).hash(&mut mark);
        }
        for workspace in &self.list {
            workspace.space.tick_mark().hash(&mut mark);
        }
        mark.finish()
    }

    /// Whether a session on screen printed since this was last asked, and whether anything
    /// out of sight changed: sessions behind others, and workspaces not in front.
    pub fn take_printed(&mut self) -> (bool, bool) {
        (
            std::mem::take(&mut self.printed),
            std::mem::take(&mut self.behind),
        )
    }

    /// When the workspace in front wants drawing again by itself (`Space::state_wake`). None
    /// once the last has gone, as the loop goes round to end.
    pub fn state_wake(&self) -> Option<std::time::Instant> {
        self.list.get(self.active)?.space.state_wake()
    }

    /// The soonest a program's synchronized update runs out of time, in any workspace.
    pub fn update_deadline(&self) -> Option<std::time::Instant> {
        self.list
            .iter()
            .filter_map(|w| w.space.update_deadline())
            .min()
    }

    /// Whether anything in any workspace is timed from a moment just past (`App::soon`), or
    /// a notification waits for its gap: the loop looks as often as it did while one is.
    pub fn soon(&self) -> bool {
        // Its five and twenty seconds are the window's to keep: nothing else wakes it then.
        if !self.stoppings.is_empty() {
            return true;
        }
        self.notifier.waiting() || self.list.iter().any(|w| w.space.soon())
    }

    /// Lets every app take what came in, and answers the requests that brings. Returns
    /// whether anything changed.
    /// What changes in a workspace not in front is out of sight but for its tile in the bar,
    /// which the tick brings up to date.
    pub fn poll(&mut self) -> bool {
        // A workspace held by its server hears what the window draws round it before it
        // draws its next frame.
        self.tell_chrome();
        let mut changed = false;
        let shown = self.shown();
        let look = self.agents_look.elapsed() >= AGENTS_LOOK;
        if look {
            self.agents_look = Instant::now();
        }
        for (index, workspace) in self.list.iter_mut().enumerate() {
            workspace.space.set_in_front(shown == Some(index));
            let mut here = workspace.space.poll();
            if look {
                here |= follow_agents(workspace);
            }
            if let Some(server) = &workspace.server {
                while let Ok(request) = server.requests.try_recv() {
                    workspace.space.serve(request);
                    here = true;
                }
            }
            let (printed, behind) = workspace.space.take_printed();
            if index == self.active {
                changed |= here;
                self.printed |= printed;
                self.behind |= behind;
            } else {
                self.behind |= here || printed || behind;
            }
        }
        changed |= self.notify();
        changed |= self.layer.is_some() && self.read_machine(false);
        #[cfg(debug_assertions)]
        {
            if self.layer.as_ref().is_some_and(|l| l.tab == Tab::Machine)
                && self
                    .list
                    .get_mut(self.active)
                    .and_then(|w| w.space.machine_client())
                    .is_none()
            {
                changed |= self.stand_in_reading();
            }
        }
        // What came of a row's answer sent from here, from whichever workspace heard: shown
        // while the layer that pressed it is up, and gone with it.
        let notes: Vec<_> = (self.list.iter_mut())
            .flat_map(|workspace| workspace.space.take_answer_notes())
            .collect();
        for words in notes {
            self.note_answer(words);
            changed = true;
        }
        if self.layer.is_none() {
            self.answer_note = None;
        }
        let count = self.list.len();
        let active = self.active;
        self.settle();
        // News changes what the tiles say, and with it whether the bar shares the status bar's
        // row: fitted only on the next key or tick, a frame drew the tiles' own row over the
        // status bar.
        if !self.list.is_empty() {
            // After what was asked for is done, so Machine is read as it opens. With the last
            // workspace gone the window goes too, and there's nothing to draw it over.
            changed |= self.poll_watch(Instant::now());
            changed |= self.poll_stops(crate::machine::Moment::now());
            changed |= self.fit();
        }
        changed || count != self.list.len() || active != self.active
    }

    /// Gives the workspace in front what waits in all of them, for its inbox.
    fn share_inbox(&mut self) {
        let active = self.active;
        // The rows Notifications lists, so the bell counts what the tab does.
        let rows = self.waiting();
        for (index, workspace) in self.list.iter_mut().enumerate() {
            workspace
                .space
                .set_inbox_shared((index == active).then(|| rows.clone()));
        }
    }

    /// Passes what's new in any workspace to the notifier while Cellix is behind another
    /// window, and takes a notification from it when one is due.
    fn notify(&mut self) -> bool {
        let on = |space: &Space| space.notifies();
        let front_on = self.list.get(self.active).is_none_or(|w| on(&w.space));
        for workspace in &mut self.list {
            let fresh = workspace.space.take_fresh();
            if workspace.space.desktop() || self.focused || !front_on || !on(&workspace.space) {
                continue;
            }
            let name = name_of(&workspace.space);
            for (title, needs_you) in fresh {
                (self.notifier).push_kind(&name, &title, needs_you);
            }
        }
        let due = self.notifier.due(Instant::now());
        let any = due.is_some();
        self.notifications.extend(due);
        any
    }

    /// Acts on what the apps asked for, and lets go of those that quit.
    fn settle(&mut self) {
        if self.list.is_empty() {
            return;
        }
        let request = self.space_mut().take_workspace_request().filter(|request| {
            if !self.space().desktop() {
                return true;
            }
            let allowed = match request {
                WorkspaceRequest::SetupHarness(root)
                | WorkspaceRequest::AdoptHarness(root)
                | WorkspaceRequest::ManageHarness(root)
                | WorkspaceRequest::ScheduleBrief(root, ..)
                | WorkspaceRequest::OpenAndStart(root, _) => root == self.space().root(),
                WorkspaceRequest::Open(_)
                | WorkspaceRequest::Next
                | WorkspaceRequest::Previous
                | WorkspaceRequest::Above(Tab::Workspaces) => false,
                _ => true,
            };
            if !allowed {
                self.space().say("Open this workspace in Cellix Desktop");
            }
            allowed
        });
        match request {
            Some(WorkspaceRequest::Open(root)) => {
                let index = self.open(root);
                self.switch(index);
            }
            Some(
                WorkspaceRequest::SetupHarness(ref root) | WorkspaceRequest::AdoptHarness(ref root),
            ) => match dunce::canonicalize(root) {
                Ok(folder) if folder.is_dir() => {
                    let index = if self.space().root() == root {
                        self.active
                    } else {
                        self.open(folder)
                    };
                    self.switch(index);
                    let adopt = matches!(request, Some(WorkspaceRequest::AdoptHarness(_)));
                    self.space_mut().run(if adopt {
                        Command::AdoptProjectHarness
                    } else {
                        Command::SetupProjectHarness
                    });
                }
                _ => self.space_mut().say(format!(
                    "Workspace folder is unavailable: {}",
                    root.display()
                )),
            },
            Some(WorkspaceRequest::ManageHarness(root)) => {
                if let Ok(folder) = dunce::canonicalize(&root)
                    && folder.is_dir()
                {
                    let index = self.open(folder);
                    self.switch(index);
                    self.space_mut().run(Command::ManageProjectHarness);
                } else {
                    self.space_mut().say(format!(
                        "Workspace folder is unavailable: {}",
                        root.display()
                    ));
                }
            }
            Some(WorkspaceRequest::ScheduleBrief(root, revision, ids)) => {
                if let Ok(folder) = dunce::canonicalize(&root)
                    && folder.is_dir()
                {
                    let index = self.open(folder);
                    self.switch(index);
                    self.space_mut().schedule_brief(revision, ids);
                } else {
                    self.space_mut().say(format!(
                        "Workspace folder is unavailable: {}",
                        root.display()
                    ));
                }
            }
            Some(WorkspaceRequest::OpenAndStart(root, program)) => {
                let index = self.open(root);
                self.switch(index);
                self.list[index].space.open_agent(&program);
            }
            Some(WorkspaceRequest::Next) => {
                let next = (self.active + 1) % self.list.len();
                self.switch(next);
            }
            Some(WorkspaceRequest::Previous) => {
                let count = self.list.len();
                self.switch((self.active + count - 1) % count);
            }
            Some(WorkspaceRequest::Attend(_, key))
                if key.starts_with(cellix_wire::InboxItem::STOP) =>
            {
                self.show_tab(Tab::Machine);
            }
            Some(WorkspaceRequest::Attend(root, key)) => {
                if let Some(index) = self.find(&root) {
                    self.switch(index);
                    self.list[index].space.attend(&key);
                }
            }
            // Named by key alone, which can't say which of two under one key was shown: nothing
            // is done. No version sends these (#107, 8).
            Some(WorkspaceRequest::Dismiss(..) | WorkspaceRequest::ClearFinished) => {}
            Some(WorkspaceRequest::Above(tab)) => self.above(tab),
            None => {}
        }
        self.share_inbox();
        // A quit chain stops if the one asked said Cancel.
        let asked = self.quitting.as_deref();
        let cancelled = asked.and_then(|root| self.find(root)).is_some_and(|index| {
            let app = &self.list[index].space;
            !app.quit() && !app.asking()
        });
        if cancelled {
            self.quitting = None;
        }
        let closing = self.closing.as_deref().and_then(|root| self.find(root));
        if let Some(index) =
            closing.filter(|&i| !self.list[i].space.quit() && !self.list[i].space.asking())
        {
            // Cancelled: a later quit is Cellix's, whose agents are kept to resume.
            self.list[index].space.set_closing_workspace(false);
            self.closing = None;
        }
        while let Some(index) = self.list.iter().position(|w| w.space.quit()) {
            let mut gone = self.list.remove(index);
            let root = gone.space.root().to_path_buf();
            // Kept for the next run, as when Cellix quits; any error went to the app already.
            if self.list.is_empty() {
                // The window goes with it, and what follows can take long.
                self.take_stops_back();
            }
            #[cfg(test)]
            if let Some(at_finish) = &mut self.at_finish {
                at_finish();
            }
            let finished = gone.space.finish();
            if gone.space.waits_for_another() {
                let before = std::mem::replace(&mut self.unwritten, Ok(()));
                self.unwritten = crate::terminal::both(before, finished);
            }
            drop(gone);
            let closed = self.closing.as_deref() == Some(root.as_path());
            // A workspace closed from its tile is let go; one that goes as Cellix quits opens
            // again next time, whether or not anything is left running in it.
            if closed {
                crate::hold::forget_open(&root);
            } else if self.bar && !cfg!(test) {
                // Tests run on whatever machine they're on, whose own list this is.
                crate::hold::remember_open(&root);
            }
            if closed {
                self.closing = None;
            } else if self.quitting.is_none() {
                // Quitting one quits Cellix: the others are asked in turn.
                self.quitting = Some(root.clone());
            }
            if self.list.is_empty() {
                self.quit = true;
                return;
            }
            if self.active > index || self.active >= self.list.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.switched = true;
            if self.list.len() == 1 {
                self.fit();
            }
        }
        if self
            .quitting
            .as_ref()
            .is_some_and(|asked| self.find(asked).is_none())
        {
            self.active = 0;
            let next = self.list[0].space.root().to_path_buf();
            self.quitting = Some(next);
            self.list[0].space.run(Command::Quit);
            // It may have quit at once, with nothing to ask.
            self.settle();
        }
        self.follow_keys();
    }

    /// The workspace on screen: the one in front, unless the first screen stands over them all.
    fn shown(&self) -> Option<usize> {
        (!self.choosing && self.active < self.list.len()).then_some(self.active)
    }

    /// Tells each workspace whether it's the one on screen, settles where the keyboard starts in
    /// one that's there for the first time in this run (`App::place_keys`), and has each tell
    /// its programs where the keys are: one behind another workspace hasn't them.
    pub fn follow_keys(&mut self) {
        let shown = self.shown();
        for (index, workspace) in self.list.iter_mut().enumerate() {
            let space = &mut workspace.space;
            space.set_in_front(shown == Some(index));
            if space.in_front() {
                space.place_keys();
            }
            space.tell_keys();
        }
    }

    fn find(&self, root: &Path) -> Option<usize> {
        self.list.iter().position(|w| w.space.root() == root)
    }

    /// Closes one workspace as quitting closes Cellix: it asks about unsaved files and
    /// what's running first.
    fn close(&mut self, index: usize) {
        self.switch(index);
        self.closing = Some(self.space().root().to_path_buf());
        self.space_mut().set_closing_workspace(true);
        self.space_mut().run(Command::Quit);
    }

    /// Resumes everything that stopped with the machine, in every workspace.
    fn resume_all(&mut self) {
        let mut count = 0;
        for workspace in &mut self.list {
            count += workspace.space.revive_all();
        }
        let agents = if count == 1 { "session" } else { "sessions" };
        self.space().say(format!("Resumed {count} {agents}"));
    }

    fn stopped(&self) -> usize {
        self.list.iter().map(|w| w.space.stopped_count()).sum()
    }

    fn on_bar(&self, y: u16) -> bool {
        self.shows_bar() && y + 1 == self.size.1
    }

    fn measure(&self) -> Rc<dyn Measure> {
        self.space().measure()
    }

    fn theme(&self) -> &Theme {
        self.space().theme()
    }

    /// A distance in the bar: as given where text is measured, whole cells where it isn't,
    /// so nothing rounds onto its neighbour.
    fn room(&self, cells: f32) -> f32 {
        if self.measure().in_cells() {
            cells.ceil()
        } else {
            cells
        }
    }

    fn font() -> Font {
        Font {
            size: BAR_SIZE,
            ..Font::default()
        }
    }

    fn text_width(&self, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let measure = self.measure();
        measure.width(text, Self::font())
    }

    /// Where each tile goes, and the button for a new one after them.
    fn spans(&self) -> (Vec<Span>, f32) {
        let plain = self.measure().in_cells();
        let round = |x: f32| if plain { x.ceil() } else { x };
        let mut x = 1.0;
        let mut spans = Vec::new();
        for (index, workspace) in self.list.iter().enumerate() {
            let (mark, word, _) = self.word(&workspace.space);
            let mut width =
                self.room(PAD) + self.mark_room(mark) + self.text_width(&name_of(&workspace.space));
            if !word.is_empty() {
                width += self.room(WORD_GAP) + self.text_width(&word);
            }
            // Only the tile in front has its ×, so the gaps between the others stay even;
            // a middle click closes any of them.
            width += if index == self.active {
                self.room(CLOSE)
            } else {
                self.room(PAD)
            };
            let start = x;
            x = round(x + width);
            spans.push(Span { start, end: x });
            x += round(BETWEEN);
        }
        // Whole cells make the words longer. Leave Resume and the
        // small New Workspace button reachable even with many folders.
        // Share the same shortened spans with drawing and hit testing.
        if plain && !spans.is_empty() {
            let resume = self
                .resume_label()
                .map_or(0.0, |label| self.resume_width(&label) + BETWEEN);
            let limit = f32::from(self.size.0) - 1.0 - resume - self.new_width(false);
            if x > limit {
                let slot = ((limit - 1.0) / spans.len() as f32).floor().max(0.0);
                x = 1.0;
                for span in &mut spans {
                    let width = (span.end - span.start).min((slot - BETWEEN).max(0.0));
                    span.start = x;
                    span.end = x + width;
                    x += (width + BETWEEN).min(slot);
                }
            }
        }
        (spans, x)
    }

    /// Where the machine's name starts: ending where the status bar's last words end. None
    /// when it would reach the tiles, New Workspace or Resume: a long name, as some machines
    /// have, gives way rather than covering them.
    fn machine_x(&self) -> Option<f32> {
        // In the status bar's row it stands before Compass and the bell.
        let edge = f32::from(self.size.0) - 1.0;
        // The bar's one gap before its items, where they're placed by pixels.
        let end = match (self.space().status_words_end(), self.space().status_tail()) {
            (Some(words), Some(_)) if self.one_bar() => words,
            // Over a server, which says only the cell the first item starts in: its ink is at
            // least the chip's air into it, so the name ends at least the one gap before that.
            // At a column before the cell it stood 30 to 33 px from the item (the ui-expert's
            // review of 0.39); its exact end comes with 1.40's words_end.
            (_, Some(tail)) if self.one_bar() => {
                let measure = self.measure();
                match (
                    crate::measures::columns(LINE_AIR, measure.as_ref()),
                    crate::measures::columns(STATUS_ITEM_GAP, measure.as_ref()),
                ) {
                    (Some(air), Some(gap)) => f32::from(tail) + air - gap,
                    _ => f32::from(tail) - 1.0,
                }
            }
            _ => edge,
        };
        let x = end - self.text_width(&self.machine);
        let resume = self
            .resume_label()
            .map_or(0.0, |l| self.resume_width(&l) + 1.5);
        let (_, new_end) = self.new_button();
        (x - resume >= new_end + 1.5).then_some(x)
    }

    /// What the Resume button says, when something stopped.
    fn resume_label(&self) -> Option<String> {
        let stopped = self.stopped();
        if stopped == 0 {
            return None;
        }
        let what = if stopped == 1 { "Session" } else { "Sessions" };
        Some(format!("Resume {stopped} {what}"))
    }

    fn resume_width(&self, label: &str) -> f32 {
        self.room(PAD) + self.room(MARK) + self.room(GAP) + self.text_width(label) + self.room(PAD)
    }

    /// The Resume button's place at the right, when something stopped: its start and label.
    fn resume_button(&self) -> Option<(f32, String)> {
        let label = self.resume_label()?;
        let width = self.resume_width(&label);
        let right = self
            .machine_x()
            .map_or(f32::from(self.size.0) - 1.0, |x| x - 1.5);
        Some(((right - width).floor(), label))
    }

    fn bar_hit(&self, mouse: &MouseEvent) -> Option<BarHit> {
        let x = if self.measure().in_cells() {
            f32::from(mouse.x) + 0.5
        } else {
            mouse.fine_x
        };
        let (spans, _) = self.spans();
        for (index, span) in spans.iter().enumerate() {
            if x >= span.start && x < span.end {
                let on_close = x >= span.end - self.room(CLOSE);
                let shows_close = index == self.active;
                return Some(if on_close && shows_close {
                    BarHit::Close(index)
                } else {
                    BarHit::Tile(index)
                });
            }
        }
        let (start, end) = self.new_button();
        if x >= start && x < end {
            return Some(BarHit::New);
        }
        let (start, label) = self.resume_button()?;
        let end = start
            + self.room(PAD)
            + self.room(MARK)
            + self.room(GAP)
            + self.text_width(&label)
            + self.room(PAD);
        (x >= start && x < end).then_some(BarHit::ResumeAll)
    }

    fn hovered(&self, span: &Span) -> bool {
        self.hover.is_some_and(|(x, y)| {
            self.on_bar(y) && f32::from(x) + 0.5 >= span.start && f32::from(x) + 0.5 < span.end
        })
    }

    fn bar_mouse(&mut self, mouse: MouseEvent) {
        self.hover = Some((mouse.x, mouse.y));
        let hit = self.bar_hit(&mouse);
        self.pointed = hit.is_some();
        match (mouse.kind, hit) {
            (MouseKind::Left, Some(BarHit::Tile(index))) => self.switch(index),
            (MouseKind::Left, Some(BarHit::Close(index)))
            | (MouseKind::Middle, Some(BarHit::Tile(index) | BarHit::Close(index))) => {
                self.close(index);
            }
            (MouseKind::Left, Some(BarHit::New)) => self.space_mut().run(Command::OpenWorkspace),
            (MouseKind::Left, Some(BarHit::ResumeAll)) => self.resume_all(),
            _ => {}
        }
    }

    /// The mark, word and their colour for a tile: what its agents are doing, and how full
    /// the fullest one's context is.
    fn word(&self, app: &Space) -> (Mark, String, Rgb) {
        let (mark, mut word, mut color) = self.state_word(app.tile_state());
        if let Some(percent) = app.context_percent() {
            if !word.is_empty() {
                word.push_str(" · ");
            }
            word.push_str(&format!("{percent}%"));
            let theme = self.theme();
            if percent >= crate::transcript::FULL {
                color = theme.error;
            } else if percent >= crate::transcript::WARN {
                color = theme.attention;
            }
        }
        (mark, word, color)
    }

    /// The mark, word and their colour for a tile's state.
    fn state_word(&self, state: TileState) -> (Mark, String, Rgb) {
        let theme = self.theme();
        let dim = theme.gutter.fg;
        match state {
            TileState::NeedsYou => (
                Mark::Dot(theme.attention),
                "needs you".into(),
                theme.attention,
            ),
            TileState::Working => (Mark::Spin(theme.accent), "working".into(), dim),
            // The marks a tab shows and only those: green for a finished turn, where the tile
            // had a check; and nothing where a tab has nothing to say, where an idle terminal's
            // tile had a dark dot and an empty one a ring, which no tab has.
            TileState::Done(at) => (Mark::Dot(theme.git_added), format!("done {}", ago(at)), dim),
            // Stopped, its dot is dimmed, as an ended program's tab dims its mark: with none,
            // it stood beside chips that each had one (0.11.0's final review).
            TileState::Stopped(_) => (Mark::Dot(theme.disabled), "stopped".into(), dim),
            TileState::Idle | TileState::Nothing => (Mark::None, String::new(), dim),
        }
    }

    fn visible_layout_rows(&self) -> Vec<LayoutRow> {
        let mut rows = self.layout_rows();
        let max = rows
            .len()
            .saturating_sub(self.size.1.saturating_sub(1) as usize);
        rows.drain(1..1 + self.layout_top.min(max));
        rows
    }
    fn layout_rows(&self) -> Vec<LayoutRow> {
        let mut rows = Vec::new();
        if !self.space().desktop() {
            rows.push(LayoutRow::Workspaces);
            rows.extend((0..self.list.len()).map(LayoutRow::Workspace));
            rows.push(LayoutRow::Divider);
        }
        rows.push(LayoutRow::Agents);
        for (i, w) in self.list.iter().enumerate() {
            let agents = w.space.agent_rows();
            if agents.is_empty() {
                continue;
            }
            rows.push(LayoutRow::Group(i));
            // By what needs the person, each agent's helpers right under it: sorted on their
            // own, they stood apart from the agent that started them (to-do #128).
            let rail = self.space().agents_rail();
            let listed = RailLine::of(&agents, rail).into_iter();
            rows.extend(listed.map(|(a, line)| LayoutRow::Agent(i, Box::new(a), line)));
        }
        rows
    }

    fn draw_layout_row(&self, grid: &mut Grid, y: u16, row: &LayoutRow) {
        let theme = self.theme();
        let measure = self.measure();
        let cells = measure.in_cells();
        let rail = self.space().agents_rail();
        let right = rail - 3;
        let active = match row {
            LayoutRow::Workspace(i) => *i == self.active,
            LayoutRow::Agent(i, a, _) => {
                *i == self.active && self.space().layout_session_active(&a.session)
            }
            _ => false,
        };
        if let LayoutRow::Agent(i, a, line) = row {
            let look = (theme, measure.as_ref());
            let shown = (a.as_ref(), line.goes.as_slice(), active);
            let fold = paint_rail_agent(grid, (y, rail), shown, line.folded, look.0, look.1);
            if let Some(cells) = fold {
                self.folds.borrow_mut().push((cells, *i, a.session.clone()));
            }
            return;
        }
        let mut base = theme.activity;
        let mut ground = base.bg;
        if active {
            let fill = theme.row_active;
            ground = fill;
            if cells {
                base.bg = fill;
                grid.fill(Rect::new(1, y, rail - 2, 1), base);
            }
            grid.panel(
                Bounds::cells(1., y as f32 + 0.09, (rail - 2) as f32, 0.82),
                20,
                Some(fill),
                None,
            );
        }
        // The quiet words keep 4.5 to 1 on the row's own ground, a chosen row's included.
        let dim = Style {
            fg: crate::theme::readable(theme.gutter.fg, ground, 4.5),
            ..base
        };
        let name = Style {
            fg: theme.text.fg,
            bold: active,
            ..base
        };
        let heading = Style { bold: true, ..dim };
        let mark = |grid: &mut Grid, m: Mark| {
            let x = (right - 1) as f32;
            match m {
                Mark::Spin(color) => grid.spinner(x, y, crate::dock::MARK_SIZE, color, base),
                Mark::Dot(color) => grid.dot(x, y, crate::dock::MARK_SIZE, color, base),
                _ => {}
            }
        };
        match row {
            LayoutRow::Workspaces => {
                grid.label_at(2.5, 2, y, "WORKSPACES", heading, right, 83);
                grid.label(right - 1, y, "+", dim, rail - 1);
            }
            LayoutRow::Divider => {
                grid.hairline(
                    Bounds::cells(1., y as f32 + 0.94, (rail - 2) as f32, 0.),
                    theme.border,
                );
                grid.put_str(
                    1,
                    y,
                    &"─".repeat((rail - 2) as usize),
                    Style {
                        painted: true,
                        fg: theme.border,
                        ..base
                    },
                    rail - 1,
                );
            }
            LayoutRow::Agents => {
                grid.label_at(2.5, 2, y, "AGENTS", heading, 11, 83);
                // The order's words give way where they would touch the title.
                let title = measure.width(
                    "AGENTS",
                    Font {
                        size: 83,
                        bold: true,
                        ..Font::default()
                    },
                );
                let order = measure.width(
                    "by what needs you",
                    Font {
                        size: 86,
                        ..Font::default()
                    },
                );
                if f32::from(right) - order >= 2.5 + title + 2.0 {
                    grid.label_right(right, y, "by what needs you", dim, 86);
                }
            }
            LayoutRow::Group(i) => {
                grid.label_at(2.5, 2, y, &name_of(&self.list[*i].space), dim, right, 88);
            }
            LayoutRow::Workspace(i) => {
                let app = &self.list[*i].space;
                let title = name_of(app);
                let initial = crate::dock::initial(Icon::Program, &title).unwrap_or('·');
                let color = [theme.git_added, theme.claude_mark(), theme.gemini_mark()][*i % 3];
                crate::dock::paint_program_mark(
                    grid,
                    Bounds::cells(2.5, y as f32 + 0.1, 2., 0.8),
                    (Icon::Program, color, Some(initial)),
                    base.bg,
                );
                let letter = Style {
                    fg: color,
                    painted: true,
                    bold: true,
                    ..base
                };
                let column = if measure.in_cells() { 3 } else { 2 };
                grid.put_str(column, y, &initial.to_string(), letter, 4);
                if active {
                    grid.put_str(
                        1,
                        y,
                        "✓",
                        Style {
                            fg: theme.accent,
                            ..letter
                        },
                        2,
                    );
                }
                let (branch, dirty) = app.layout_branch();
                let branch = crate::context::elide(branch, 10., measure.as_ref());
                let end = right - 5;
                let width = measure.width(
                    &branch,
                    Font {
                        size: 87,
                        ..Font::default()
                    },
                );
                let stop = end.saturating_sub(width.ceil() as u16 + 1);
                let title = crate::context::elide(&title, (stop - 6) as f32, measure.as_ref());
                grid.label_at(6., 6, y, &title, name, stop, 100);
                if !branch.is_empty() {
                    // The selected row already supplies a background. A
                    // second chip inside it crowded the branch's letters.
                    grid.label_right(end, y, &branch, dim, 87);
                }
                if dirty {
                    grid.dot((right - 4) as f32, y, 0.54, theme.git_modified, base);
                }
                mark(grid, self.state_word(app.tile_state()).0);
            }
            // Painted above, as Desktop's own list paints its rows.
            LayoutRow::Agent(..) => {}
        }
    }
    pub fn draw(&self, grid: &mut Grid) {
        self.draw_terminal(grid);
        // Keep local and server-backed terminal windows on the same grid.
        grid.clear_regions();
    }

    fn draw_terminal(&self, grid: &mut Grid) {
        // One without the layer takes its rows away, once it's on the screen.
        let record = crate::rows_shown::Recording::begin(&self.layer_draws);
        if self.choosing {
            grid.with_cells(self.measure().in_cells(), |grid| self.draw_choice(grid));
            return;
        }
        self.tell_chrome();
        if self.layer.is_some() {
            // Under the layer only the foot shows, so only the foot is drawn. The workspace's
            // own draw shows none of it, so a card under the layer stands its time again once
            // the layer has gone (codex-106's recheck of 0.39.2).
            if let Some(app) = self.space().as_local() {
                app.draw_hidden();
            }
            self.space().draw_foot(grid);
            grid.with_cells(self.measure().in_cells(), |grid| {
                self.draw_layer(grid, &record);
            });
        } else {
            self.space().draw(grid);
            self.folds.borrow_mut().clear();
            if self.space().agents_layout() {
                for (y, row) in self
                    .visible_layout_rows()
                    .iter()
                    .take(self.size.1.saturating_sub(1) as usize)
                    .enumerate()
                {
                    self.draw_layout_row(grid, y as u16, row);
                }
            }
        }
        if self.shows_bar() {
            // With a row of its own under the status bar, the foot is those two rows, and
            // what's left of the window under them is shared out round both.
            grid.foot = if self.one_bar() { 1 } else { 2 };
            // Lifted within its row, for air between the bar and the window's edge, where
            // the pixel tiers can place it. On a row with room, a chip is tall enough for its
            // words to stand in its middle and the row has air under it: nothing is lifted.
            let from = grid.painted_so_far();
            grid.with_cells(self.measure().in_cells(), |grid| self.draw_bar(grid));
            if crate::measures::roomy(self.measure().as_ref()) {
                if !self.one_bar() {
                    // Two rows at the foot read as a pair: as much between what's drawn in
                    // them as over the first and under the second.
                    let to = grid.painted_so_far();
                    let lower = |grid: &mut Grid, (from, to): (usize, usize), by: f32| {
                        let to = to.min(grid.paint.len());
                        for paint in grid.paint.iter_mut().take(to).skip(from) {
                            paint.lift(-cellix_render::units(by));
                        }
                    };
                    lower(grid, self.space().status_paint(), PAIR.0);
                    lower(grid, (from, to), -PAIR.1);
                }
                self.draw_new_tip(grid, self.size.1.saturating_sub(1));
                return;
            }
            // On a shared bar the tip is drawn once that's raised: raised with it, its top stood
            // on the page's last row.
            if !self.one_bar() {
                self.draw_new_tip(grid, self.size.1.saturating_sub(1));
            }
            let raise = |grid: &mut Grid, (from, to): (usize, usize)| {
                use cellix_render::Paint;
                let to = to.min(grid.paint.len());
                for paint in grid.paint.iter_mut().take(to).skip(from) {
                    paint.lift(cellix_render::units(BAR_LIFT));
                    // A mark a whole row tall, as the branch's is, has its ink at the row's
                    // top once the bar is raised. Raised with the words as well, its tip
                    // was in the row above, whose picture isn't moved down with the bar's:
                    // a sliver of it showed over the bar.
                    let with_words = match paint {
                        Paint::Text { .. } => true,
                        Paint::Icon { bounds, .. } => bounds.h < cellix_render::UNIT,
                        Paint::Spinner { .. } => true,
                        _ => false,
                    };
                    if with_words {
                        paint.lift(cellix_render::units(WORD_LIFT));
                    }
                }
            };
            let to = grid.painted_so_far();
            raise(grid, (from, to));
            if self.one_bar() {
                // The status bar's own words are in the row too, and stand level with the
                // workspaces' beside them.
                raise(grid, self.space().status_paint());
                self.draw_new_tip(grid, self.size.1.saturating_sub(1));
            }
        }
    }

    fn draw_bar(&self, grid: &mut Grid) {
        let theme = self.theme();
        let y = self.size.1.saturating_sub(1);
        let base = theme.workspaces;
        let shared = self.one_bar();
        let pictures = !self.measure().in_cells();
        if !shared {
            grid.fill(Rect::new(0, y, self.size.0, 1), base);
        }
        let (spans, _) = self.spans();
        let right = self.size.0.saturating_sub(1);
        for (index, (workspace, span)) in self.list.iter().zip(&spans).enumerate() {
            let active = index == self.active;
            if span.end <= span.start {
                continue;
            }
            let hovered = self.hovered(span);
            let chip = Bounds::cells(
                span.start,
                f32::from(y) + self.chip_inset(),
                span.end - span.start,
                1.0 - 2.0 * self.chip_inset(),
            );
            // The workspace in front is in the accent, with everything on it in the colour
            // that reads there. Without pictures there's no chip, and its name is brighter.
            // Under the layer above them all, the one it was opened from is outlined, and
            // the others are dimmed.
            let layered = self.layer.is_some();
            let ink = (active && pictures && !layered).then_some(theme.button_text);
            let dimmed = layered && !active;
            if active && layered {
                let line = crate::theme::mix(theme.border, theme.text.fg, 0.35);
                grid.panel(chip, CHIP_RADIUS, None, Some(line));
            } else if active {
                let fill = if pictures { theme.accent } else { theme.tint };
                grid.panel(chip, CHIP_RADIUS, Some(fill), None);
            } else if hovered {
                grid.panel(chip, CHIP_RADIUS, Some(theme.row_hover), None);
            }
            let base = if !pictures && (active || hovered) {
                let bg = if active { theme.tint } else { theme.row_hover };
                let style = Style { bg, ..base };
                grid.fill(
                    Rect::new(span.start as u16, y, (span.end - span.start) as u16, 1),
                    style,
                );
                style
            } else {
                base
            };
            let (mark, word, color) = self.word(&workspace.space);
            let close = if active {
                self.room(CLOSE)
            } else {
                self.room(PAD)
            };
            let right = if pictures {
                right
            } else {
                (span.end - close).max(0.) as u16
            };
            let mut x = span.start + self.room(PAD);
            if !pictures && x >= f32::from(right) {
                continue;
            }
            // On the accent the spinner is in the chip's ink, and every dot keeps its own
            // colour in a ring of the ink 2 px wide, so it reads as what it says: plain, the
            // needs-you dot stood on the accent at 1.23:1 (1.09:1 light), and the others were
            // the ink's, telling nothing apart (0.11.0's release review).
            let shown = match (ink, mark) {
                (Some(ink), Mark::Dot(color)) => Mark::Ringed(color, ink),
                (Some(ink), Mark::Spin(_)) => Mark::Spin(ink),
                (_, mark) => mark,
            };
            self.draw_mark(grid, (x, y), shown, base);
            x += self.mark_room(mark);
            let name = name_of(&workspace.space);
            let name = if pictures {
                name
            } else {
                crate::context::elide(
                    &name,
                    (f32::from(right) - x).max(0.),
                    self.measure().as_ref(),
                )
            };
            // Behind a layer, another workspace's name steps back to the quiet words'
            // colour, never under 4.5 to 1: halfway to the ground it was 2 to 1 in the light
            // theme (#197).
            let bright = if active {
                theme.text.fg
            } else if dimmed {
                crate::theme::readable(theme.gutter.fg, base.bg, 4.5)
            } else {
                base.fg
            };
            let name_style = Style {
                fg: ink.unwrap_or(bright),
                ..base
            };
            label(grid, (x, y), &name, name_style, right);
            x += self.text_width(&name);
            if !word.is_empty()
                && (pictures
                    || x + self.room(WORD_GAP) + self.text_width(&word) <= f32::from(right))
            {
                x += self.room(WORD_GAP);
                // What a workspace is doing keeps its colour behind a layer too, held to 4.5
                // to 1: "needs you", halfway to the ground, was the hardest thing in the foot to
                // read and the one a person has to notice (#197).
                let color = crate::theme::readable(color, base.bg, 4.5);
                let said = Style {
                    fg: ink.unwrap_or(color),
                    ..base
                };
                label(grid, (x, y), &word, said, right);
            }
            if active {
                // A glyph stands on its column in a console. Centre the
                // close in its three-column hit area, clear of the name.
                let inset = if self.measure().in_cells() { 1.0 } else { 0.3 };
                let close = span.end - self.room(CLOSE) + inset;
                let quiet = Style {
                    fg: ink.unwrap_or(theme.gutter.fg),
                    ..base
                };
                grid.glyph(close, y, Icon::Close, quiet.fg, "×", quiet);
            }
        }
        self.draw_new_button(grid, y, base);
        if shared {
            // A rule between the workspaces and what the status bar says after them.
            let end = self.new_button().1;
            // A notice starts at the next whole column the bar leaves it.
            // Centre the rule in the actual gap, including the fraction left over.
            let start = if self.space().showing_server_notice() {
                (end + AFTER).ceil()
            } else {
                end + AFTER
            };
            let x = (end + start) / 2.0;
            let rule = Bounds::cells(x, f32::from(y) + 0.28, 0.0, 0.44);
            grid.hairline(rule, theme.border);
        }
        // The machine's name at the right, so it's plain which one this is.
        let machine_style = Style {
            fg: theme.gutter.fg,
            ..base
        };
        if let Some(x) = self.machine_x() {
            label(grid, (x, y), &self.machine, machine_style, right);
        }
        if let Some((start, text)) = self.resume_button() {
            let width = self.room(PAD)
                + self.room(MARK)
                + self.room(GAP)
                + self.text_width(&text)
                + self.room(PAD);
            let chip = Bounds::cells(
                start,
                f32::from(y) + self.chip_inset(),
                width,
                1.0 - 2.0 * self.chip_inset(),
            );
            let on_it = self.hover.is_some_and(|(x, hy)| {
                self.on_bar(hy) && f32::from(x) + 0.5 >= start && f32::from(x) + 0.5 < start + width
            });
            // A quiet button, as every one that isn't the main action is.
            let fill = theme.secondary(base.bg, on_it);
            grid.panel(chip, CHIP_RADIUS, Some(fill), None);
            let base = if pictures {
                base
            } else {
                let style = Style { bg: fill, ..base };
                grid.fill(Rect::new(start as u16, y, width as u16, 1), style);
                style
            };
            let style = Style {
                fg: theme.text.fg,
                ..base
            };
            grid.small_glyph(
                start + self.room(PAD),
                y,
                Icon::Play,
                theme.accent,
                "▶",
                Style {
                    fg: theme.accent,
                    ..base
                },
            );
            label(
                grid,
                (start + self.room(PAD) + self.room(MARK) + self.room(GAP), y),
                &text,
                style,
                right,
            );
        }
    }

    /// How far the bar's chips stand in from the top and bottom of their row: on a row with
    /// room, as far as the status bar's items do (#159).
    fn chip_inset(&self) -> f32 {
        if !crate::measures::roomy(&*self.measure()) {
            CHIP_INSET
        } else if self.one_bar() {
            crate::measures::ONE_ROW_CHIP.0
        } else {
            crate::measures::FOOT_CHIP.0
        }
    }

    /// The button that opens another folder as a workspace: labelled, so it says what it
    /// does, with a tip above it on hover.
    fn draw_new_button(&self, grid: &mut Grid, y: u16, base: Style) {
        let theme = self.theme();
        let (start, end) = self.new_button();
        let on_it = self.hover.is_some_and(|(x, hy)| {
            let x = f32::from(x) + 0.5;
            self.on_bar(hy) && x >= start && x < end
        });
        let chip = Bounds::cells(
            start,
            f32::from(y) + self.chip_inset(),
            end - start,
            1.0 - 2.0 * self.chip_inset(),
        );
        // A quiet button, with a hover that shows: it took a picked row's wash, and a menu's
        // hover under the pointer, which on the frame were 1.07 to 1 apart.
        let fill = theme.secondary(base.bg, on_it);
        grid.panel(chip, CHIP_RADIUS, Some(fill), None);
        let right = self.size.0.saturating_sub(1);
        let base = if self.measure().in_cells() {
            let style = Style { bg: fill, ..base };
            grid.fill(Rect::new(start as u16, y, (end - start) as u16, 1), style);
            style
        } else {
            base
        };
        let mark = start + self.room(PAD);
        let plus = Style {
            fg: theme.accent,
            ..base
        };
        // In the middle of its room, which alone is the middle of the chip: a tenth of a
        // column in, it stood 31 px from the chip's left and 24 from its right.
        let font = cellix_render::Font {
            size: 120,
            ..cellix_render::Font::default()
        };
        let wide = self.measure().width("+", font);
        let at = if self.measure().in_cells() {
            mark
        } else {
            mark + (self.room(MARK) - wide) / 2.0
        };
        let from = grid.painted_so_far();
        grid.label_at(at, mark as u16, y, "+", plus, right, 120);
        // Alone, it's raised onto the chip's middle (`measures::lone_plus_lift`).
        if !self.new_label_fits(start) {
            grid.lift_since(
                from,
                crate::measures::lone_plus_lift(self.measure().as_ref()),
            );
        }
        let text = Style {
            fg: theme.text.fg,
            ..base
        };
        let x = mark + self.room(MARK) + self.room(GAP);
        // The tip names the button when only the plus fits.
        if self.new_label_fits(start) {
            label(grid, (x, y), NEW_WORKSPACE, text, right);
        }
    }

    /// The tip over the button that opens a workspace, while the pointer is on it. Drawn
    /// after the bar, and over it: on the status bar's row, or, where the workspaces share
    /// that, beside the button in it. The row over a shared bar is the page's, and its
    /// workspace, a server's too, can't know of a tip drawn here: an edit under it counted as
    /// shown (codex-review on ada17e45f, 4).
    fn draw_new_tip(&self, grid: &mut Grid, y: u16) {
        let theme = self.theme();
        let (start, end) = self.new_button();
        let on_it = self.hover.is_some_and(|(x, hy)| {
            let x = f32::from(x) + 0.5;
            self.on_bar(hy) && x >= start && x < end
        });
        // The tip stays out of the way of what the button opened.
        if !on_it || self.measure().in_cells() || self.space().overlay_is_open() {
            return;
        }
        let font = Font {
            size: TIP_SIZE,
            ..Font::default()
        };
        let wide = self.measure().width(NEW_WORKSPACE_TIP, font) + 2.0;
        let shared = self.one_bar();
        let from = if shared { end + BETWEEN } else { start };
        let left = from.min(f32::from(self.size.0) - wide - 1.0).max(0.0);
        // The row above the bar: a tip covers a row whole, never part of one. On a row with
        // room it's as tall as its words' ink and `LINE_AIR` over and under it make it
        // (`measures::tip_box`), at the top of its row with its words, so its shadow ends
        // inside the row, as the app's tips over the bar stand.
        let roomy = crate::measures::roomy(self.measure().as_ref());
        let y = if shared { y + 1 } else { y };
        let row = f32::from(y) - 1.0;
        let tip = crate::measures::tip_box(self.measure().as_ref(), TIP_SIZE);
        let pixels = self.measure().cell_pixels().map(|(_, row)| row as f32);
        let painted = grid.painted_so_far();
        let top = match (tip, pixels) {
            (Some((_, tall)), Some(pixels)) => {
                // In a shared bar it's in the row's middle, level with the words beside it.
                let tall = tall.min(pixels);
                let over = if shared {
                    ((pixels - tall) / 2.0).round() / pixels
                } else {
                    0.0
                };
                let mut bounds = Bounds::cells(left, row + over, wide, 0.0);
                let unit = cellix_render::UNIT as f32;
                bounds.h = (tall * unit / pixels).round() as i32;
                grid.exact_popup(bounds, CHIP_RADIUS, theme.popup, theme.popup_border);
                // Its words in its middle.
                row + over - ((pixels - tall) / 2.0).round() / pixels
            }
            _ => {
                let inset = crate::app::TIP_INSET;
                let bounds = Bounds::cells(left, row + inset, wide, 1.0 - inset * 2.0);
                grid.popup(bounds, CHIP_RADIUS, theme.popup, theme.popup_border);
                row
            }
        };
        // Kept to the rows over the bar: see the tips the app draws there. Raised, it's kept
        // to its own row: the row over that one may not be drawn where this one is. On a shared
        // bar its shadow too stays off the page.
        let first = if roomy || shared {
            y.saturating_sub(1)
        } else {
            0
        };
        grid.keep_to_rows(painted, first, y);
        let colour = (theme.popup_dim, false);
        grid.text_run(
            (left + 1.0, top),
            left + wide,
            NEW_WORKSPACE_TIP,
            colour,
            font,
        );
    }

    /// The first screen's column: its left edge, width and top row.
    fn choice_rows(&self) -> (u16, u16, u16) {
        let rail = self.space().rail_width();
        let room = self.size.0.saturating_sub(rail);
        let width = 76.min(room.saturating_sub(6));
        let left = rail + (room.saturating_sub(width)) / 2;
        let top = (self.size.1 / 5).max(2);
        (left, width, top)
    }

    /// The row of the first workspace on the first screen; each takes two.
    fn first_choice(&self) -> u16 {
        self.choice_rows().2 + 6
    }

    fn choice_at(&self, y: u16) -> Option<usize> {
        let offset = y.checked_sub(self.first_choice())?;
        let index = usize::from(offset / 2);
        (offset % 2 == 0 && index < self.list.len()).then_some(index)
    }

    fn open_all_row(&self) -> u16 {
        self.first_choice() + 2 * self.list.len() as u16 + 1
    }

    fn choose(&mut self, index: usize) {
        self.choosing = false;
        self.active = index;
        self.switched = true;
        self.fit();
    }

    fn choose_mouse(&mut self, mouse: MouseEvent) {
        self.hover = Some((mouse.x, mouse.y));
        if mouse.kind != MouseKind::Left {
            return;
        }
        if self.on_quit(mouse.x, mouse.y) {
            self.quit = true;
            return;
        }
        let picked = self
            .choice_at(mouse.y)
            .or_else(|| (mouse.y == self.open_all_row()).then_some(self.active));
        if let Some(index) = picked {
            self.choose(index);
        }
    }

    /// Where Quit stands on the first screen, beside Open.
    fn quit_link(&self) -> Rect {
        let (left, ..) = self.choice_rows();
        let measure = self.measure();
        let open = crate::measures::button_cells(OPEN, measure.as_ref());
        let quit = crate::measures::button_cells(QUIT, measure.as_ref());
        let x = left + open.chars().count() as u16 + crate::measures::BUTTON_GAP;
        Rect::new(x, self.open_all_row(), quit.chars().count() as u16, 1)
    }

    /// The button at the end of the first screen's foot, which quits as it does on every
    /// other screen, from the same place.
    fn quit_button(&self) -> Option<Rect> {
        crate::app::quit_cell(self.size)
    }

    /// Whether a place on the first screen is one of its ways out.
    fn on_quit(&self, x: u16, y: u16) -> bool {
        let link = self.quit_link();
        // A column either side of the word counts, so it isn't a pixel hunt.
        let near = y == link.y && x + 1 >= link.x && x <= link.right();
        near || self.quit_button().is_some_and(|cell| cell.contains(x, y))
    }

    /// Up and Down pick a workspace on the first screen, and Enter opens it. The key that
    /// quits Cellix quits here too: every workspace stays as it is, for next time.
    fn choose_key(&mut self, key: KeyEvent) {
        if self.space().command_for(key) == Some(Command::Quit) {
            self.quit = true;
            return;
        }
        let count = self.list.len();
        match key.key {
            Key::Up => self.active = (self.active + count - 1) % count,
            Key::Down => self.active = (self.active + 1) % count,
            Key::Enter => self.choose(self.active),
            _ => {}
        }
    }

    /// The first screen, when Cellix started away from a project with work running here: the
    /// app's frame, with what's running to pick from.
    fn draw_choice(&self, grid: &mut Grid) {
        let theme = self.theme();
        let base = theme.text;
        let (width, height) = self.size;
        grid.roomy = crate::measures::roomy(self.measure().as_ref());
        grid.row_air = (self.measure().row_air() * 100.0).round() as u16;
        grid.fill(Rect::new(0, 0, width, height), base);
        // The frame round it, as round any page: the rail where there is one, and the bar at
        // the foot. What's between is a sheet, as the file is, so the terminal's window
        // padding meets the frame's colour here too.
        let rail = self.space().rail_width();
        grid.fill(Rect::new(0, 0, rail, height), theme.activity);
        grid.edge = Some(theme.activity.bg);
        let bottom = height.saturating_sub(1);
        grid.fill(Rect::new(0, bottom, width, 1), theme.status);
        label(grid, (1.5, bottom), &self.machine, theme.status, width);
        if !self.measure().in_cells() {
            let sheet = Rect::new(rail, 0, width.saturating_sub(rail), bottom);
            let bounds = Bounds::inset(sheet, 0.0, 0.0);
            crate::app::sheet_edge(grid, bounds, theme.activity.bg, theme.border);
        }

        let (left, column, top) = self.choice_rows();
        let right = left + column;
        let heading = Style {
            bold: true,
            fg: theme.heading,
            ..base
        };
        grid.label_at(f32::from(left), left, top, "Cellix", heading, right, 180);
        let dim = Style {
            fg: theme.gutter.fg,
            ..base
        };
        let count = self.list.len();
        let what = if count == 1 {
            "workspace is"
        } else {
            "workspaces are"
        };
        let line = format!(
            "{count} {what} open on {}. Pick one to carry on.",
            self.machine
        );
        grid.label(left, top + 2, &line, dim, right);
        // The section's name sits half a row nearer its list than the line above it.
        let section = format!("RUNNING ON {}", self.machine.to_uppercase());
        if self.measure().in_cells() {
            grid.label_at(f32::from(left), left, top + 4, &section, dim, right, 80);
        } else {
            let font = Font {
                size: 80,
                bold: true,
                ..Font::default()
            };
            let at = (f32::from(left), f32::from(top) + 4.45);
            grid.text_run(at, f32::from(right), &section, (dim.fg, false), font);
        }
        // Names, what each is doing, and where, each in a column of its own.
        let word_x = f32::from(left) + 20.0;
        let path_x = f32::from(left) + 42.0;
        for (index, workspace) in self.list.iter().enumerate() {
            let y = self.first_choice() + 2 * index as u16;
            let row = Rect::new(left, y, column, 1);
            let hovered = self.hover.is_some_and(|(x, hy)| row.contains(x, hy));
            let chip = Bounds::cells(
                f32::from(left) - 1.0,
                f32::from(y) - 0.28,
                f32::from(column) + 2.0,
                1.56,
            );
            if index == self.active {
                grid.panel(chip, CHIP_RADIUS, Some(theme.tint), None);
            } else if hovered {
                grid.panel(chip, CHIP_RADIUS, Some(theme.row_hover), None);
            }
            let base = if self.measure().in_cells() && (index == self.active || hovered) {
                let bg = if index == self.active {
                    theme.tint
                } else {
                    theme.row_hover
                };
                let style = Style { bg, ..base };
                grid.fill(row, style);
                style
            } else {
                base
            };
            let dim = Style { bg: base.bg, ..dim };
            // The marks a tile and a tab show: a spinner while it works, where this was a
            // still blue dot.
            let (mark, word, color) = self.word(&workspace.space);
            self.draw_mark(grid, (f32::from(left), y), mark, base);
            let strong = Style { bold: true, ..base };
            label(
                grid,
                (f32::from(left) + 1.8, y),
                &name_of(&workspace.space),
                strong,
                right,
            );
            let word = if word.is_empty() {
                "open".to_string()
            } else {
                word
            };
            label(grid, (word_x, y), &word, Style { fg: color, ..base }, right);
            let room = f32::from(right) - path_x;
            let root = tilde(workspace.space.root());
            let path = crate::palette::path_cut_at(&root, room, BAR_SIZE, &*self.measure());
            label(grid, (path_x, y), &path, dim, right);
        }
        let last = self.first_choice() + 2 * count.saturating_sub(1) as u16;
        let rule = Bounds::cells(
            f32::from(left),
            f32::from(last) + 1.95,
            f32::from(column),
            0.0,
        );
        grid.hairline(rule, theme.border);
        // Open the picked one, and the way out beside it: the buttons every screen has, the
        // main one filled and the other quiet, where they were words in the accent and grey.
        let y = self.open_all_row();
        let measure = self.measure();
        // Where there are pictures the cells keep the ground and the chip is painted round
        // over them: in its fill they stood as a square block behind it.
        let cells = measure.in_cells();
        let ground = |fill| if cells { fill } else { base.bg };
        let open = crate::measures::button_cells(OPEN, measure.as_ref());
        let filled = Style {
            fg: theme.button_text,
            bg: ground(theme.button),
            ..base
        };
        grid.button(left, y, &open, OPEN, theme.button, filled);
        // The way out, beside it and at the end of the foot, where it is on every other
        // screen.
        let leaving = self.hover.is_some_and(|(x, y)| self.on_quit(x, y));
        let quit = self.quit_link();
        let quiet = theme.secondary(base.bg, leaving);
        let style = Style {
            fg: theme.text.fg,
            bg: ground(quiet),
            ..base
        };
        let cells = crate::measures::button_cells(QUIT, measure.as_ref());
        grid.button(quit.x, quit.y, &cells, QUIT, quiet, style);
        if let Some(cell) = self.quit_button() {
            let on_it = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
            crate::app::draw_quit(
                grid,
                cell,
                on_it || leaving,
                (theme, measure.as_ref(), true),
                None,
            );
        }
        // What the pointer is on says what it does, where the keys are named otherwise.
        let hint = if leaving {
            "Quits Cellix. Every workspace stays as it is, for next time"
        } else {
            "↑ ↓ to pick, Ctrl+Q to quit, or run cellix in a folder"
        };
        let hint_x = (f32::from(right) - self.text_width(hint)).max(f32::from(quit.right() + 2));
        label(grid, (hint_x, y), hint, dim, right);
    }
}

/// What a workspace's chip shows before its name: the marks a tab shows for what its agents
/// are doing, a spinner while they work, a dot in the colour of what needs the person and a
/// green one for a finished turn, a dimmed one once it stopped, and nothing where a tab would
/// show nothing.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Dot(Rgb),
    Spin(Rgb),
    /// A dot standing in a ring of the second colour: any dot on a filled chip.
    Ringed(Rgb, Rgb),
    None,
}

/// How much bigger the ring round a dot on a filled chip is than the dot, across: 2 px either
/// side of a dot of about 11 at the tour's size.
const RING: f32 = 1.37;

impl Workspaces {
    /// A tile's mark at `x`: the spinner and dots at the size a spinner beside the status bar's
    /// words is, a little before where a word would start, so as much air stands between
    /// them and the name as between the chip's edge and them.
    fn draw_mark(&self, grid: &mut Grid, (x, y): (f32, u16), mark: Mark, base: Style) {
        let size = crate::measures::WAIT_SPIN;
        let at = x - MARK_LEAD;
        // How wide a mark `size` rows tall is, in columns.
        let measure = self.measure();
        let across = |size: f32| {
            size * crate::measures::rows_to_columns(measure.as_ref()) / measure.row_air()
        };
        match mark {
            Mark::Spin(color) => grid.spinner(at, y, size, color, base),
            Mark::Dot(color) => grid.dot(at, y, size, color, base),
            Mark::Ringed(color, ring) => {
                let wider = (across(size * RING) - across(size)) / 2.0;
                grid.dot(at - wider, y, size * RING, ring, base);
                grid.dot(at, y, size, color, base);
            }
            Mark::None => {}
        }
    }

    /// The columns a tile's mark takes before its name, with the air after it: none where
    /// it has none, so its name has the chip's padding before it as at its other end.
    fn mark_room(&self, mark: Mark) -> f32 {
        if mark == Mark::None {
            0.0
        } else {
            self.room(MARK) + self.room(GAP)
        }
    }
}

/// One agent's row in the agents layout's list, from the list's edge to `rail`: its mark and
/// name, a helper's a step in under its agent's with a line bent round to it, how long since
/// what it's doing changed, and that state's mark. The terminal's Workspaces rail and
/// Desktop's, which a workspace draws itself, draw it alike.
pub(crate) fn paint_rail_agent(
    grid: &mut Grid,
    (y, rail): (u16, u16),
    (a, goes, active): (&crate::agents::Row, &[bool], bool),
    folded: Option<usize>,
    theme: &Theme,
    measure: &dyn Measure,
) -> Option<Rect> {
    use crate::agents::Urgency;
    let cells = measure.in_cells();
    let right = rail - 3;
    let mut base = theme.activity;
    let mut ground = base.bg;
    if active || a.urgency == Urgency::NeedsYou {
        let fill = if active {
            theme.row_active
        } else {
            theme.row_hover
        };
        ground = fill;
        if cells {
            base.bg = fill;
            grid.fill(Rect::new(1, y, rail - 2, 1), base);
        }
        grid.panel(
            Bounds::cells(1., y as f32 + 0.09, (rail - 2) as f32, 0.82),
            20,
            Some(fill),
            None,
        );
    }
    // The quiet words keep 4.5 to 1 on the row's own ground, a chosen row's included.
    let dim = Style {
        fg: crate::theme::readable(theme.gutter.fg, ground, 4.5),
        ..base
    };
    let name = Style {
        fg: theme.text.fg,
        bold: active,
        ..base
    };
    // A helper's mark stands under its agent's name, with the line bent round from its
    // agent's mark, as in the side pane: two columns in, its line was hardly seen and joined
    // nothing (the review of to-do #128's pictures).
    let depth = goes.len() as u8;
    let indent = 4 * u16::from(depth);
    let mark_x = 2.5 + 3.5 * f32::from(depth);
    let places = |step: u8| {
        // Down from the middle of the mark over it, as that mark is painted.
        let from = 3.2 + 3.5 * f32::from(step);
        ((from, from + 2.8), 3 + 4 * u16::from(step))
    };
    let look = (measure, theme);
    crate::agents::paint_thread(grid, (y, 1), &places, (goes, a.family), look, base);
    if a.family.heading {
        // A quiet line, no agent: a press on it offers to put those under it under another.
        let words = Font {
            size: 85,
            ..Font::default()
        };
        let offer = measure.width(crate::agents::PUT_UNDER, words);
        let end = f32::from(right);
        let both = 2.0 + measure.width(&a.name, words) + offer + 1.0 <= end;
        let stop = if both { end - offer - 1.0 } else { end };
        let said = cellix_components::measures::elide_in(&a.name, stop - 2.0, words, measure);
        grid.label_at(2.0, 2, y, &said, dim, stop.ceil() as u16, 85);
        if both {
            let accent = Style {
                fg: theme.accent,
                ..base
            };
            grid.label_right_at(end, right, y, crate::agents::PUT_UNDER, accent, 85);
        }
        return None;
    }
    if let Some(slot) = a.family.leads {
        crate::agents::lead_bar(grid, (1.0, 1), y, slot, look, base);
    }
    let mark = |grid: &mut Grid, m: Mark| {
        let x = (right - 1) as f32;
        match m {
            Mark::Spin(color) => grid.spinner(x, y, crate::dock::MARK_SIZE, color, base),
            Mark::Dot(color) => grid.dot(x, y, crate::dock::MARK_SIZE, color, base),
            _ => {}
        }
    };
    let color = crate::dock::icon_colour(a.icon, theme);
    let letter = crate::dock::initial(a.icon, &a.name);
    let bounds = Bounds::cells(mark_x, y as f32 + 0.17, 2., 0.66);
    crate::dock::paint_program_mark(grid, bounds, (a.icon, color, letter), base.bg);
    let mut buf = [0; 4];
    let fallback = match letter {
        Some(c) => c.encode_utf8(&mut buf),
        None => crate::toolbar::fallback(a.icon),
    };
    grid.put_str(
        2 + indent,
        y,
        fallback,
        Style {
            fg: color,
            painted: true,
            ..base
        },
        5 + indent,
    );
    let (state, dot) = match a.urgency {
        Urgency::NeedsYou => ("needs you", Mark::Dot(theme.attention)),
        Urgency::Working => ("working", Mark::Spin(theme.accent)),
        Urgency::Done => ("finished", Mark::Dot(theme.git_added)),
        Urgency::Idle => ("idle", Mark::Dot(theme.disabled)),
    };
    let time = a
        .since
        .map(|at| match at.elapsed().as_secs() {
            0..60 => "<1m".into(),
            n @ 60..3600 => format!("{}m", n / 60),
            n => format!("{}h", n / 3600),
        })
        .unwrap_or_default();
    // The terminal keeps the full state words for readers who can't distinguish the dots.
    // The terminal's state words need a list wide enough to keep names beside them.
    let words = cells && right >= 28;
    // What an agent needs is said in the pill its notification has, where the list has room
    // for it beside a name; a narrow one keeps the dot (#250's board A). Its time ends before
    // the pill, and the name a column before the time.
    let want = crate::agents::want_of(a);
    let pill = (a.urgency == Urgency::NeedsYou && right >= 28).then(|| {
        let wide = crate::agents::said_width(want, measure, crate::app::row_allows());
        f32::from(right) - wide - if cells { 1.0 } else { 0.8 }
    });
    let end = match pill {
        Some(at) => at.floor() as u16,
        None if words => right - 12,
        None => right - 2,
    };
    let stop = end.saturating_sub(time.len() as u16 + 1);
    // As far after its mark on a helper's row as on its lead's.
    let name_x = 6.0 + if cells { 4.0 } else { 3.5 } * f32::from(depth);
    let size = if grid.roomy { 92 } else { 100 };
    // A lead is bold, as in the side pane's list, and so is one that needs the person.
    let bold = a.urgency == Urgency::NeedsYou || a.family.leads.is_some();
    let font = Font {
        size,
        bold,
        ..Font::default()
    };
    // A lead's name gives way to its chevron, and to the count after it.
    let chevron = match (a.family.folded, folded) {
        (None, _) => 0.0,
        (_, None) => 3.0,
        (_, Some(count)) => 4.0 + count.to_string().len() as f32,
    };
    let room = f32::from(stop.saturating_sub(6 + indent)) - chevron;
    let title = cellix_components::measures::elide_in(&a.name, room, font, measure);
    let mut after = grid.label_at(
        name_x,
        6 + indent,
        y,
        &title,
        Style { bold, ..name },
        stop,
        size,
    );
    let mut fold = None;
    if a.family.folded.is_some() {
        let x = name_x + measure.width(&title, font) + 0.6;
        let (cells, next) =
            crate::agents::draw_fold(grid, (x, after), y, (folded, stop), measure, dim);
        after = next.1;
        fold = Some(cells);
    }
    // A helper says it is one, quietly, after its name, where there's room, as the side
    // pane's list has it.
    if depth > 0 && title == a.name {
        let x = name_x + measure.width(&title, font) + crate::agents::HELPER_GAP;
        let word = Font {
            size: 85,
            ..Font::default()
        };
        if x + measure.width(crate::agents::HELPER, word) < f32::from(stop) {
            grid.label_at(x, after + 1, y, crate::agents::HELPER, dim, stop, 85);
        }
    }
    if let Some(at) = pill {
        grid.label_right_at(at, end, y, &time, dim, 87);
        let from = grid.paint.len();
        crate::agents::draw_needs_you(
            grid,
            (f32::from(right), y),
            (want, crate::app::row_allows()),
            look,
            base.bg,
        );
        // It stands on the row's own fill here: as tall as a pill with the row to itself, it
        // all but filled that, two outlines a pixel or two apart.
        for paint in &mut grid.paint[from..] {
            if let cellix_render::Paint::Panel { inset, radius, .. } = paint {
                *inset = true;
                // Half its own height: rounder than that, its ends come to a point.
                *radius = 40;
            }
        }
        return fold;
    }
    let time_cell = if cells && !words {
        right - 2
    } else {
        right - 12
    };
    grid.label_right_at((right - 2) as f32, time_cell, y, &time, dim, 87);
    if words || !cells {
        grid.put_str(
            right - 11,
            y,
            state,
            Style {
                painted: true,
                ..dim
            },
            right - 1,
        );
    }
    mark(grid, dot);
    fold
}

fn label(grid: &mut Grid, (x, y): (f32, u16), text: &str, style: Style, right: u16) {
    grid.label_at(x, x.round() as u16, y, text, style, right, BAR_SIZE);
}

/// What a workspace is called: its folder's name.
fn name_of(space: &Space) -> String {
    space.name()
}

/// A path from home written with `~`.
fn tilde(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => {
            let parts: Vec<String> = rest
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            format!("~/{}", parts.join("/"))
        }
        None => path.display().to_string(),
    }
}

/// How long ago, in a word or two.
fn ago(at: Instant) -> String {
    let seconds = at.elapsed().as_secs();
    match seconds {
        0..60 => "just now".to_string(),
        60..3600 => format!("{}m ago", seconds / 60),
        _ => format!("{}h ago", seconds / 3600),
    }
}

/// Count actual windows, including ones connected to a workspace server.
/// A Cellix from before the broker answers only the comments probe.
pub fn open_elsewhere(root: &Path) -> bool {
    #[cfg(unix)]
    if let Some(showing) = cellix_agent::route::showing(root) {
        return showing.desktop + showing.terminal > 0;
    }
    cellix_agent::request(root, "comments").is_ok()
}

// ---------------------------------------------------------------------------------------
// The layer above every workspace

impl Workspaces {
    /// Brings the layer up on `tab`, or puts it away when it's up on that tab already: a
    /// press on the bar's item for the tab in front closes it.
    fn above(&mut self, tab: Tab) {
        if self.layer.as_ref().is_some_and(|layer| layer.tab == tab) {
            self.layer = None;
            return;
        }
        self.show_tab(tab);
    }

    /// The layer up on `tab`, as it was if it was up already.
    fn show_tab(&mut self, tab: Tab) {
        self.space_mut().cancel_compass_open();
        if self.space().desktop() && tab == Tab::Workspaces {
            return;
        }
        let fresh = self.layer.is_none();
        let layer = self.layer.get_or_insert_with(|| Layer::new(tab));
        let unread = layer.tab == Tab::Machine && tab != Tab::Machine;
        if layer.tab != tab {
            layer.machine_page.answer(false);
            self.stop_shown.unseen();
        }
        if unread {
            // Its numbers are of now, and nothing reads them while another tab is up.
            let by_cpu = layer.machine_page.by_cpu;
            layer.machine_page = Default::default();
            layer.machine_page.by_cpu = by_cpu;
            layer.tops[Tab::Machine.index()] = 0;
        }
        if tab == Tab::Machine && (fresh || layer.tab != tab) {
            self.openings += 1;
        }
        layer.tab = tab;
        layer.choosing = false;
        if fresh || unread {
            self.read_machine(true);
        }
        // All projects shown is looking: what it says since the last look counts from the
        // look before this one for as long as the layer stays up.
        if tab == Tab::Projects && !self.layer.as_ref().is_some_and(|l| l.looked) {
            let seen = self.space_mut().compass_looked();
            if let Some(layer) = &mut self.layer {
                layer.looked = true;
                layer.page = crate::compass_view::Page::all(seen);
            }
        }
    }

    /// Reads again what Cellix keeps on this machine, for Workspaces: now, or when it's been
    /// a while. Says whether it read. Never on Machine, which only looks: this asks every
    /// project's folder and session, which can hang, and puts aside what a restart ended.
    fn read_machine(&mut self, now: bool) -> bool {
        if self
            .list
            .get(self.active)
            .is_some_and(|w| w.space.desktop())
        {
            return false;
        }
        let Some(layer) = &mut self.layer else {
            return false;
        };
        if layer.tab == Tab::Machine {
            return false;
        }
        if !now && layer.read_at.is_some_and(|at| at.elapsed() < MACHINE_LOOK) {
            return false;
        }
        layer.read_at = Some(Instant::now());
        #[cfg(test)]
        CARD_READS.with(|reads| reads.set(reads.get() + 1));
        // Tests run on whatever machine they're on, whose own list this is: they say what's
        // there themselves.
        if !cfg!(test) {
            layer.machine = crate::hold::projects_with_activity();
        }
        true
    }

    /// Has this window read the machine for its Machine page, from now on.
    pub(crate) fn watch_machine(&mut self) {
        self.watch = crate::machine::Watch::start();
    }

    /// Asks for a reading where one is due at `now`, which is only while Machine is up, and shows
    /// the one that came, or that none does. It waits for none.
    fn poll_watch(&mut self, now: Instant) -> bool {
        let open = (self.layer.as_ref())
            .is_some_and(|layer| layer.tab == Tab::Machine)
            .then_some(self.openings);
        let (server, changed) = self.poll_machine_state(open);
        if server {
            if let Some(watch) = &mut self.watch {
                watch.poll(None, now);
            }
            return changed;
        }
        let watch = self.watch.as_mut();
        match watch.and_then(|watch| watch.poll(open, now)) {
            Some(Ok(busy)) => self.machine_read(busy),
            Some(Err(why)) => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.fail(why);
                }
                // A question about a job went with the rows.
                self.stop_shown.unseen();
                self.clamp_machine();
            }
            None => return changed,
        }
        true
    }

    /// Begins the stop just answered so, at once: its time is counted from the answer. In a window
    /// that reads no machine it's left, as nothing there could be stopped.
    fn begin_stop(&mut self, mut of: Stopped) {
        let Some(watch) = &self.watch else {
            return;
        };
        let Some((_, socket, id, offer)) = self.job_stop.take() else {
            return;
        };
        self.stops_begun += 1;
        of.nth = self.stops_begun;
        match watch.stop(crate::machine::Wanted { socket, id, offer }) {
            Ok(stopping) => self.stoppings.push((stopping, of)),
            Err(why) => self.tell_came(vec![(of, why.into())]),
        }
    }

    /// Says what came of the stops under way, by `now`, whichever page is up. It waits for none.
    fn poll_stops(&mut self, now: crate::machine::Moment) -> bool {
        let mut over = Vec::new();
        for (mut stopping, of) in std::mem::take(&mut self.stoppings) {
            match stopping.poll(now) {
                Some(came) => over.push((of, came)),
                None => self.stoppings.push((stopping, of)),
            }
        }
        if over.is_empty() {
            return false;
        }
        self.tell_came(over);
        true
    }

    /// Tells what came of stops. Where not all of a job is known to have ended, that stays in
    /// Notifications till another stop settles it; the status row says one in passing.
    fn tell_came(&mut self, over: Vec<(Stopped, crate::machine::Came)>) {
        use crate::machine::{Came, Nothing};
        let new = self.stops_told.len();
        for (of, came) in over {
            self.stops_ended.extend(came.ended());
            if came == Came::Nothing(Nothing::Ended) {
                self.stops_ended.insert(of.job.0);
            }
            self.stops_told.push(StopTold {
                of,
                came,
                since: Instant::now(),
                occurrence: crate::inbox::occurrence(),
                dropped: false,
            });
        }
        for told in &mut self.stops_told {
            told.came.know(&self.stops_ended);
        }
        // One that sent nothing and isn't shown now never is: not as what's shown in its place is
        // dismissed either.
        let hidden: Vec<usize> = (self.stops_told.iter().enumerate())
            .filter(|(_, told)| !told.sent() && !self.stands(told))
            .map(|(at, _)| at)
            .collect();
        for at in hidden {
            self.stops_told[at].dropped = true;
        }
        // One that's told of after a later one of its job is no news, but for what it left open.
        let late = |told: &StopTold| {
            (self.stops_told.iter()).any(|other| told.before(other) && other.sent())
        };
        let said = (self.stops_told[new..].iter())
            .map(|told| (self.stands(told), told))
            .filter(|(stands, told)| *stands || !late(told))
            .max_by_key(|(stands, told)| (*stands, told.sent(), told.of.nth));
        if let Some((_, told)) = said {
            let detail = told.came.detail(told.of.containers);
            self.space()
                .say_machine(format!("{}. {detail}", told.title()));
        }
    }

    /// Whether what came of a stop is still to be known, and so in Notifications.
    fn stands(&self, told: &StopTold) -> bool {
        if told.dropped || told.plain() {
            return false;
        }
        !self.stops_told.iter().any(|other| {
            // One that sent nothing takes no notice from one that did: neither that all ended,
            // nor what's still said of it.
            let same = other.of.job == told.of.job;
            let silenced = same && !told.sent() && other.sent();
            (told.before(other) && told.settled_by(other))
                || silenced && (other.plain() || self.stands(other))
        })
    }

    /// Takes back every stop nothing was sent of yet, and begins no more: the window is going for
    /// good. Not as its page is shut, nor while a quit can still be cancelled.
    pub(crate) fn take_stops_back(&mut self) {
        self.stoppings.clear();
        self.watch = None;
    }

    /// A reading of this machine, for Machine while it's up. The list's order stands while
    /// the pointer is on it.
    pub fn machine_read(&mut self, busy: crate::machine::Busy) {
        let now = self.press_clock().0;
        self.machine_read_at(busy, now);
    }

    /// The same, for a reading that came at `now`.
    fn machine_read_at(&mut self, busy: crate::machine::Busy, now: Instant) {
        if !(self.layer.as_ref()).is_some_and(|layer| layer.tab == Tab::Machine) {
            return;
        }
        let laid = self.lay_out_layer(None);
        let anchor = self.machine_anchor(&laid);
        if let Some(layer) = &mut self.layer {
            // The tab's rows stand two under the top, less what's scrolled past.
            // Scrolled under them, the tabs' two rows are still not the list.
            let list = (laid.list).map(|row| (row + 2).saturating_sub(layer.top()).max(2));
            let held = list
                .zip(layer.hover)
                .is_some_and(|(list, (_, y))| y >= list);
            layer.machine_page.take(busy, held, now);
        }
        self.restore_machine_anchor(anchor);
    }

    /// Keeps what's scrolled past within the page, which can grow shorter.
    fn clamp_machine(&mut self) {
        let laid = self.lay_out_layer(None);
        let shown = self.layer_area().h.saturating_sub(2);
        if let Some(layer) = &mut self.layer
            && layer.tab == Tab::Machine
        {
            layer.scroll(0, (laid.rows, shown));
        }
    }

    /// The made-up machine the tour names, read once when Machine comes up.
    #[cfg(debug_assertions)]
    fn stand_in_reading(&mut self) -> bool {
        let wanted = (self.layer.as_ref())
            .is_some_and(|l| l.tab == Tab::Machine && l.machine_page.readings == 0);
        let Some(name) = std::env::var("CELLIX_SCENE_MACHINE")
            .ok()
            .filter(|_| wanted)
        else {
            return false;
        };
        let now = self.press_clock().0;
        let readings = crate::machine::scene::readings(&name);
        // Two seconds apart, the last of them now.
        let count = readings.len() as u32;
        for (n, busy) in (1..).zip(readings) {
            let ago = std::time::Duration::from_secs(2) * (count - n);
            self.machine_read_at(busy, now.checked_sub(ago).unwrap_or(now));
        }
        true
    }

    /// Picks the row `by` rows on in Machine's list, and scrolls to it.
    fn pick_on_machine(&mut self, by: isize) {
        let stepped = self.layer.as_mut().and_then(|l| l.machine_page.step(by));
        if stepped.is_none() {
            return;
        }
        let laid = self.lay_out_layer(None);
        let shown = self.layer_area().h.saturating_sub(2);
        let Some((layer, (from, to))) = self.layer.as_mut().zip(laid.picked) else {
            return;
        };
        // As it's laid out: a row above with a reason under it takes more than one.
        let top = layer.top();
        if from < top {
            layer.scroll(from as isize - top as isize, (laid.rows, shown));
        } else if to > top + shown {
            // Its reason in view with it, and its name never scrolled off for that.
            let by = (to - shown - top).min(from - top);
            layer.scroll(by as isize, (laid.rows, shown));
        }
    }

    /// Where the layer stands: the window's work area, over the workspace in front, down to
    /// its status bar.
    fn layer_area(&self) -> Rect {
        let (width, height) = self.app_size();
        Rect::new(0, 0, width, height.saturating_sub(1))
    }

    /// A card for each workspace open here, then for each folder on the machine that isn't.
    fn cards(&self) -> Vec<Card> {
        let mut cards: Vec<Card> = (self.list.iter().enumerate())
            .map(|(index, w)| w.space.above_card(index, index == self.active))
            .collect();
        if let Some(layer) = &self.layer {
            let compass = self.space().compass();
            for (root, activity) in &layer.machine {
                if self.find(root).is_none() {
                    cards.push(Card::away(root, activity, compass));
                }
            }
        }
        cards
    }

    /// What waits in every workspace, newest first, each saying whether it's in the one the
    /// layer was opened from, and what Compass has for the person in every tracked project:
    /// once, from the workspace in front's Compass, since each reads every project.
    fn waiting(&self) -> Vec<Listed> {
        let mut rows = Vec::new();
        for (index, workspace) in self.list.iter().enumerate() {
            let root = workspace.space.root().to_path_buf();
            let place = name_of(&workspace.space);
            for item in workspace.space.inbox_items() {
                rows.push(Listed {
                    root: root.clone(),
                    place: place.clone(),
                    here: index == self.active,
                    answerable: workspace.space.answerable(&item.key),
                    asked: workspace.space.asked(&item.key),
                    item: crate::inbox::Waiting {
                        key: workspace.space.listed_key(&item.key),
                        target: workspace.space.listed_target(item),
                        ..item.clone()
                    },
                });
            }
        }
        if let Some(front) = self.list.get(self.active) {
            rows.extend(front.space.compass().listed(front.space.root()));
        }
        let front = self.list.get(self.active).map(|w| w.space.root());
        let notes = self.stops_told.iter().filter(|told| self.stands(told));
        rows.extend(notes.map(|told| told.listed(front)));
        crate::inbox::sorted(rows)
    }

    /// Lays the layer out, drawing it where there's a grid: where its controls are, and how
    /// many rows its tab in front has.
    fn lay_out_layer(&self, grid: Option<&mut Grid>) -> crate::above::Laid {
        let Some(layer) = &self.layer else {
            return crate::above::Laid::default();
        };
        let cards = self.cards();
        let rows = self.waiting();
        let untracked: Vec<PathBuf> = (cards.iter())
            .filter(|card| card.tracked == crate::above::Tracked::No)
            .map(|card| card.root.clone())
            .collect();
        let app = self.space();
        let back = name_of(app);
        let shown = Shown {
            desktop: app.desktop(),
            cards: &cards,
            counted: layer.read_at.is_some(),
            rows: &rows,
            compass: app.compass(),
            here: app.root(),
            back: &back,
            untracked: &untracked,
            now: Instant::now(),
            machine_name: &self.machine,
            said: self.answer_note,
        };
        let measure = app.measure();
        let look = (app.theme(), measure.as_ref());
        crate::above::draw(grid, self.layer_area(), (layer, &shown), look)
    }

    fn draw_layer(&self, grid: &mut Grid, record: &crate::rows_shown::Recording) {
        let laid = self.lay_out_layer(Some(grid));
        self.layer_rows.borrow_mut().note(record, laid.lines());
        self.record_machine(record);
        self.stop_drawn.set(self.stop_on(&laid));
        // Timed from their presenting, not from here (`present_answer_buttons`).
        *self.answer_drawn.borrow_mut() = (laid.spots.iter())
            .filter_map(|(rect, hit)| self.answer_button(*rect, hit))
            .collect();
    }

    /// Where `laid` has the question's Stop, and which asking it is.
    fn stop_on(&self, laid: &crate::above::Laid) -> Option<(Rect, u64)> {
        let asked = self.layer.as_ref()?.machine_page.asked()?;
        let (rect, _) = (laid.spots.iter()).find(|(_, hit)| *hit == LayerHit::StopJob)?;
        Some((*rect, asked.serial))
    }

    /// Whether the window has shown this question's Stop, where it is now, for as long as a
    /// button that ends something must stand before it takes a press or a key.
    fn stop_stood(&self) -> bool {
        let (now, arm) = self.press_clock();
        let there = self.stop_on(&self.lay_out_layer(None));
        (self.stop_shown.seen(now))
            .is_some_and(|(shown, ms)| Some(shown) == there && u128::from(ms) >= arm.as_millis())
    }

    /// The Allow or Deny at `rect`, as the layer's button clock names it.
    fn answer_button(&self, rect: Rect, hit: &LayerHit) -> Option<AnswerButton> {
        let LayerHit::Answer(row, answer) = hit else {
            return None;
        };
        let link = self.find(&row.root).map(|at| self.list[at].space.link())?;
        Some(AnswerButton {
            row: row.clone(),
            answer: *answer,
            rect,
            link,
        })
    }

    /// How long the Allow or Deny at `rect` had stood seen as it's drawn now, when the press
    /// was read: none where it hadn't (`Shown::seen`).
    fn answer_stood(&self, rect: Rect, hit: &LayerHit) -> u64 {
        let Some(button) = self.answer_button(rect, hit) else {
            return 0;
        };
        (self.answer_buttons.iter())
            .find(|(b, _)| *b == button)
            .and_then(|(_, shown)| shown.seen(self.press_clock().0))
            .map_or(0, |((), ms)| u64::from(ms))
    }

    /// The time, and how long a row must stand before a press on it that approves, removes or
    /// stops something takes: the workspace in front's clock where it's in this process.
    fn press_clock(&self) -> (Instant, std::time::Duration) {
        match self.list.get(self.active).and_then(|w| w.space.as_local()) {
            Some(app) => app.press_clock(),
            None => (Instant::now(), crate::app::DIALOG_ARM),
        }
    }

    /// Whether a place on the foot is one of the items that open the layer: Workspaces',
    /// Compass's and the bell.
    fn opens_layer(&self, mouse: &MouseEvent) -> bool {
        let app = self.space();
        let (x, y) = (mouse.x, mouse.y);
        if y + 1 != app.size().1 {
            return false;
        }
        let on = |spot: Option<(u16, u16)>| spot.is_some_and(|(at, end)| x >= at && x < end);
        on(app.state_sign())
            || on(app.status_workspaces())
            || on(app.status_compass())
            || on(app.status_bell())
    }

    /// The pointer and presses while the layer is up. On the foot they're the bar's and the
    /// status bar's as ever, and a press there on anything but what opens the layer puts it
    /// away first: what it does is in a workspace.
    fn layer_mouse(&mut self, mouse: MouseEvent) {
        let area = self.layer_area();
        if !area.contains(mouse.x, mouse.y) {
            self.machine_state.cancel_down();
            if let Some(layer) = &mut self.layer {
                layer.hover = None;
            }
            let press = matches!(mouse.kind, MouseKind::Left | MouseKind::Middle);
            if press && !self.opens_layer(&mouse) {
                self.layer = None;
            }
            if self.on_bar(mouse.y) && self.bar_owns(&mouse) {
                self.bar_mouse(mouse);
            } else {
                self.hover = None;
                self.space_mut().handle(Event::Mouse(mouse));
            }
            return;
        }
        self.hover = None;
        // Off the foot, the workspace in front has no pointer: nothing there stays lit.
        self.space_mut().unpoint();
        let Some(layer) = &mut self.layer else {
            return;
        };
        layer.hover = Some((mouse.x, mouse.y));
        if self.machine_release(&mouse) {
            return;
        }
        match mouse.kind {
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let delta = if mouse.kind == MouseKind::ScrollUp {
                    -LAYER_WHEEL
                } else {
                    LAYER_WHEEL
                };
                self.scroll_layer(delta);
            }
            MouseKind::Left => {
                let laid = self.lay_out_layer(None);
                let mut hit = (laid.spots.iter())
                    // What was drawn last is on top: a button on a card is its own.
                    .rev()
                    .find(|(rect, _)| rect.contains(mouse.x, mouse.y))
                    .map(|(_, hit)| hit.clone());
                // With the list of workspaces open, a press anywhere else only shuts it: first,
                // before anything on a row under it acts (codex-106 on 6aaa16f3, 4).
                if self.layer.as_ref().is_some_and(|l| l.choosing)
                    && !matches!(hit, Some(LayerHit::Place(_) | LayerHit::Chooser))
                {
                    if let Some(layer) = &mut self.layer {
                        layer.choosing = false;
                    }
                    return;
                }
                // A button of Machine's list takes a press only where the window showed it: one
                // the pointer has only now brought up leaves the press to its row.
                if matches!(hit, Some(LayerHit::GoTo(..) | LayerHit::AskStop(_))) {
                    let button = |line: &crate::above::Line| {
                        line.iter().find_map(|(at, wide, named, _)| match named {
                            crate::above::Named::MachineAct(key)
                                if (*at..at + wide).contains(&mouse.x) =>
                            {
                                Some(key.clone())
                            }
                            _ => None,
                        })
                    };
                    let there = (laid.lines().into_iter())
                        .find(|(at, _)| *at == mouse.y)
                        .and_then(|(_, line)| button(&line));
                    let shown = (self.layer_rows.borrow_mut())
                        .at(&self.layer_draws.borrow(), mouse.y)
                        .and_then(|(line, _)| button(line));
                    if let Some(key) = there.filter(|key| shown.as_ref() != Some(key)) {
                        hit = Some(LayerHit::Machine(key));
                    }
                }
                // A press on a row acts on the row the window showed there, unchanged, and one
                // that approves, removes or stops only once it has stood there long enough to
                // be read (claude-5, for 0.39.2).
                if let Some(hit) = &hit
                    && hit.on_row()
                {
                    let shown = self
                        .layer_rows
                        .borrow_mut()
                        .at(&self.layer_draws.borrow(), mouse.y)
                        .map(|(line, since)| (line.clone(), since));
                    let shown = shown.as_ref().map(|(line, since)| (line, *since));
                    let (now, arm) = self.press_clock();
                    let at = (mouse.x, mouse.y);
                    match crate::above::pressed(&laid, shown, at, (now, arm, hit.armed())) {
                        crate::above::Pressed::Act => {}
                        crate::above::Pressed::Changed => {
                            self.say_pressed(crate::above::CHANGED);
                            return;
                        }
                        crate::above::Pressed::JustMoved => {
                            self.say_pressed(crate::above::JUST_MOVED);
                            return;
                        }
                    }
                }
                // Allow or Deny: its workspace checks it against what's asked there now, with
                // how long the button stood, and the layer stays (#172).
                if let Some((rect, LayerHit::Answer(named, answer))) = (laid.spots.iter())
                    .rev()
                    .find(|(rect, _)| rect.contains(mouse.x, mouse.y))
                    .cloned()
                {
                    let ms = self.answer_stood(rect, &LayerHit::Answer(named.clone(), answer));
                    self.answer_row(&named, answer, ms);
                    return;
                }
                if let Some(hit) = hit
                    && !self.machine_down(&mouse, &hit)
                {
                    self.use_layer_hit(hit);
                }
            }
            _ => {}
        }
    }

    fn scroll_layer(&mut self, delta: isize) {
        let rows = self.lay_out_layer(None).rows;
        let shown = self.layer_area().h.saturating_sub(2);
        if let Some(layer) = &mut self.layer {
            layer.scroll(delta, (rows, shown));
        }
    }

    /// Keys while the layer is up: Escape goes back, Tab and the arrows across move between
    /// its tabs, the arrows up and down and the page keys scroll. The keys of the layer's own
    /// commands move to their tab or put it away; any other command's put it away and go to
    /// the workspace, as Quit's does.
    fn layer_key(&mut self, key: KeyEvent) {
        self.machine_state.cancel_down();
        let command = self.space().command_for(key);
        let page = self.layer_area().h.saturating_sub(4) as isize;
        let Some(layer) = &self.layer else {
            return;
        };
        let plain = !key.mods.ctrl && !key.mods.alt;
        let at = Tab::ALL.iter().position(|t| *t == layer.tab).unwrap_or(0);
        let choosing = layer.choosing;
        let on_machine = layer.tab == Tab::Machine;
        match key.key {
            Key::Esc if choosing => {
                if let Some(layer) = &mut self.layer {
                    layer.choosing = false;
                }
            }
            _ if self.asked_on_machine() => self.question_key(key),
            Key::Esc if self.picked_on_machine() => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.picked = None;
                }
            }
            Key::Esc => self.layer = None,
            Key::Right | Key::Left | Key::Tab | Key::BackTab if plain && self.space().desktop() => {
            }
            Key::Right | Key::Tab if plain => self.show_tab(Tab::ALL[(at + 1) % 4]),
            Key::Left | Key::BackTab if plain => self.show_tab(Tab::ALL[(at + 3) % 4]),
            Key::Down if plain && on_machine => self.pick_on_machine(1),
            Key::Up if plain && on_machine => self.pick_on_machine(-1),
            Key::Enter if plain && on_machine => {
                if let Some(hit) = self.layer.as_ref().and_then(|l| l.machine_page.entered()) {
                    self.use_layer_hit(hit.into());
                }
            }
            Key::Char(by @ ('m' | 'c')) if plain && on_machine => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.order_by(by == 'c');
                }
            }
            Key::Down if plain => self.scroll_layer(1),
            Key::Up if plain => self.scroll_layer(-1),
            Key::PageDown if plain => self.scroll_layer(page),
            Key::PageUp if plain => self.scroll_layer(-page),
            _ => match command {
                Some(Command::ShowInbox) => self.above(Tab::Notifications),
                Some(Command::ShowMachine) => self.above(Tab::Machine),
                Some(Command::ShowWorkspaces) => self.above(Tab::Workspaces),
                Some(Command::CompassAllProjects) => self.above(Tab::Projects),
                Some(_) => {
                    self.layer = None;
                    self.space_mut().handle(Event::Key(key));
                }
                None => {}
            },
        }
    }

    fn picked_on_machine(&self) -> bool {
        (self.layer.as_ref())
            .is_some_and(|l| l.tab == Tab::Machine && l.machine_page.picked.is_some())
    }

    fn asked_on_machine(&self) -> bool {
        (self.layer.as_ref())
            .is_some_and(|l| l.tab == Tab::Machine && l.machine_page.asked().is_some())
    }

    /// Puts the keyboard back on Keep Running where the question has no Stop to show, and says
    /// whether it has one.
    fn keep_unless_stop_shows(&mut self) -> bool {
        if !self.asked_on_machine() {
            return false;
        }
        let shows = self.stop_on(&self.lay_out_layer(None)).is_some();
        if !shows && let Some(layer) = &mut self.layer {
            layer.machine_page.keep_answer();
        }
        shows
    }

    /// Keys while a job's stop is asked about: Keep Running has the keyboard at first.
    fn question_key(&mut self, key: KeyEvent) {
        let shows = self.keep_unless_stop_shows();
        let Some(layer) = &mut self.layer else {
            return;
        };
        match key.key {
            Key::Esc => {
                layer.machine_page.answer(false);
            }
            Key::Down => layer.machine_page.say_all(),
            Key::Left | Key::Right | Key::Tab | Key::BackTab if shows => {
                layer.machine_page.other_answer()
            }
            Key::Enter => {
                let stop = layer.machine_page.asked().is_some_and(|a| a.on_stop);
                self.use_layer_hit(if stop {
                    LayerHit::StopJob
                } else {
                    LayerHit::KeepRunning
                });
            }
            _ => {}
        }
    }

    /// The job the person said to stop, for what ends it: its workspace's folder, its
    /// session's socket, it, and what was offered.
    /// Only a window that reads no machine has one left.
    #[cfg(test)]
    pub(crate) fn take_job_stop(
        &mut self,
    ) -> Option<(PathBuf, PathBuf, crate::machine::ProcId, u64)> {
        self.job_stop.take()
    }

    fn go_to_machine_tab(&mut self, folder: PathBuf, socket: PathBuf) {
        let Some(tab) = socket.file_stem().and_then(|s| s.to_str()) else {
            return;
        };
        self.layer = None;
        let at = match self.find(&folder) {
            Some(at) => at,
            None => self.open(folder),
        };
        self.switch(at);
        // The tab's key, as a program's news names its tab: any tab's, asking or not,
        // by a message a server already knows.
        let named = format!("{}{tab}", crate::program::SESSION);
        self.list[at].space.look_at_agent(&named);
    }

    /// Does what a press on the layer landed on.
    fn use_layer_hit(&mut self, hit: LayerHit) {
        if self.request_machine_hit(&hit) {
            return;
        }
        match hit {
            LayerHit::Tab(tab) => self.show_tab(tab),
            LayerHit::Machine(key) => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.press(key);
                }
                self.clamp_machine();
            }
            LayerHit::GoTo(folder, socket) => self.go_to_machine_tab(folder, socket),
            LayerHit::AskStop(id) => {
                self.asks += 1;
                self.stop_shown.unseen();
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.ask_stop(id, self.asks);
                }
            }
            LayerHit::KeepRunning => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.answer(false);
                }
            }
            LayerHit::EveryName => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.say_all();
                }
            }
            // By key or by press, only once it has been seen.
            LayerHit::StopJob => {
                if !self.stop_stood() {
                    return;
                }
                let Some(layer) = &mut self.layer else {
                    return;
                };
                use crate::above::machine_page::Refused;
                let of = layer.machine_page.asked().map(Stopped::of);
                match layer.machine_page.answer(true) {
                    Some(Ok(job)) => {
                        if self.machine_state.attached() {
                            if let Some(of) = of {
                                self.answer_machine_stop(of);
                            }
                        } else {
                            self.job_stop = Some(job);
                            if let Some(of) = of {
                                self.begin_stop(of);
                            }
                        }
                    }
                    Some(Err(Refused::Ended)) => self.space().say_machine(crate::above::JOB_ENDED),
                    Some(Err(Refused::Changed)) => {
                        self.space().say_machine(crate::above::JOB_CHANGED)
                    }
                    None => {}
                }
            }
            LayerHit::MachineBy(cpu) => {
                if let Some(layer) = &mut self.layer {
                    layer.machine_page.order_by(cpu);
                }
            }
            LayerHit::Back => self.layer = None,
            LayerHit::Open(index) => {
                let Some(card) = self.cards().into_iter().nth(index) else {
                    return;
                };
                self.layer = None;
                let at = match card.index {
                    Some(at) => at,
                    None => self.open(card.root.clone()),
                };
                self.switch(at);
                if card.resume {
                    self.resume_in(at);
                }
            }
            LayerHit::Stop(named) => {
                // The card the person saw, unchanged, or nothing (claude-5, for 0.39.2).
                let cards = self.cards();
                let Some(card) = named.in_cards(&cards).cloned() else {
                    self.space().say(crate::above::CHANGED);
                    return;
                };
                match card.index {
                    Some(at) => self.stop_from_layer(at),
                    None => {
                        // Closed as a tile's × closes one: it isn't opened again next time.
                        if !cfg!(test) {
                            crate::hold::forget_open(&card.root);
                        }
                        if let Some(layer) = &mut self.layer {
                            layer.machine.retain(|(root, _)| *root != card.root);
                        }
                        self.read_machine(true);
                    }
                }
            }
            LayerHit::New => {
                self.layer = None;
                self.space_mut().run(Command::OpenWorkspace);
            }
            LayerHit::Compass(hit) => self.layer_compass(hit),
            LayerHit::Filter(filter) => {
                if let Some(layer) = &mut self.layer {
                    layer.filter = filter;
                    layer.tops[2] = 0;
                }
            }
            LayerHit::Chooser => {
                if let Some(layer) = &mut self.layer {
                    layer.choosing = !layer.choosing;
                }
            }
            LayerHit::Place(place) => {
                if let Some(layer) = &mut self.layer {
                    layer.place = place;
                    layer.choosing = false;
                    layer.tops[2] = 0;
                }
            }
            // Of what the window showed, in each workspace, and nothing come since: it says how
            // many it left (#107, 8).
            LayerHit::ClearFinished => {
                let shown = self.notes_shown();
                let mut left = 0;
                for workspace in &mut self.list {
                    let root = workspace.space.root().to_path_buf();
                    let here: Vec<(String, u64)> = (shown.iter())
                        .filter(|row| row.root == root)
                        .map(|row| (row.key.clone(), row.occurrence))
                        .collect();
                    left += workspace.space.clear_shown(&here);
                }
                if let Some(said) = crate::above::cleared(left) {
                    self.space().say(said);
                }
            }
            LayerHit::Attend(named) => {
                let Some(row) = self.row_named(&named) else {
                    return;
                };
                // What Compass has for the person opens the project's page, as All projects'
                // rows do, in its workspace.
                if row.item.kind == crate::inbox::Kind::Compass {
                    let brief = crate::compass_view::View::Brief;
                    let open = crate::compass_view::Hit::Open(row.root, brief, None);
                    self.layer_compass(open);
                    return;
                }
                if row.item.key.starts_with(cellix_wire::InboxItem::STOP) {
                    self.show_tab(Tab::Machine);
                    return;
                }
                if let Some(at) = self.find(&row.root) {
                    self.layer = None;
                    self.switch(at);
                    self.list[at].space.attend(&row.item.key);
                }
            }
            // Pressed by `answer_row`, with how long it stood.
            LayerHit::Answer(..) => {}
            LayerHit::Dismiss(named) => {
                let Some(row) = self.row_named(&named) else {
                    return;
                };
                if row.item.key.starts_with(cellix_wire::InboxItem::STOP) {
                    for told in &mut self.stops_told {
                        told.dropped |= told.key() == row.item.key;
                    }
                    return;
                }
                if let Some(at) = self.find(&row.root)
                    && !self.list[at].space.dismiss(&row.item.key, named.occurrence)
                {
                    self.space().say(crate::above::CHANGED);
                }
            }
            LayerHit::Settings => {
                self.layer = None;
                self.space_mut().run(Command::OpenSettings);
            }
            LayerHit::StartAgent => {
                self.layer = None;
                self.space_mut().run(Command::ListAgents);
            }
        }
    }

    /// Sends Allow or Deny on the row `named` to its workspace, with what the row was drawn
    /// from and how long the button stood (#172).
    fn answer_row(&mut self, named: &crate::above::Row, answer: crate::above::Answering, ms: u64) {
        let Some(row) = self.row_named(named) else {
            return;
        };
        if let Some(at) = self.find(&row.root) {
            let space = &mut self.list[at].space;
            if let Some(words) = space.answer_shown(&row.item.key, named.occurrence, answer, ms) {
                self.note_answer(words);
            }
        }
    }

    /// Says what came of a press on a row that didn't act, where it was pressed: a
    /// notification's in Notifications' title, a workspace card's on the bar, as before, so
    /// no tab shows another's refusal (codex-106 on a2c1443f, 4).
    fn say_pressed(&mut self, words: &'static str) {
        if (self.layer.as_ref()).is_some_and(|layer| layer.tab == Tab::Notifications) {
            self.note_answer(words);
        } else if self.machine_state.attached() {
            self.space().say_machine(words);
        } else {
            self.space().say(words);
        }
    }

    /// Says what came of a row's answer in the layer: the latest, but an answer that couldn't
    /// be confirmed stays said over any that came after, till the layer shuts, so the person
    /// goes to see (codex-106 on e5e830bc, 3).
    fn note_answer(&mut self, words: &'static str) {
        if self.answer_note != Some(crate::above::ANSWER_UNCONFIRMED) {
            self.answer_note = Some(words);
        }
    }

    /// The notifications the layer shows now, as the window drew them.
    fn notes_shown(&self) -> Vec<crate::above::Row> {
        let draws = self.layer_draws.borrow();
        let mut shown = self.layer_rows.borrow_mut();
        (shown.rows(&draws).into_iter())
            .flat_map(|(_, line, _)| line.iter())
            .filter_map(|(.., named, _)| match named {
                crate::above::Named::Note(row) => Some(row.clone()),
                crate::above::Named::Card(_)
                | crate::above::Named::Machine(_)
                | crate::above::Named::MachineAct(_) => None,
            })
            .collect()
    }

    /// The notification a press names, as the person saw it, or None, said: a row come or
    /// gone just before never takes a press meant for another (claude-5, for 0.39.2).
    fn row_named(&self, named: &crate::above::Row) -> Option<crate::inbox::Listed> {
        let rows = self.waiting();
        let row = named.in_list(&rows).cloned();
        if row.is_none() {
            self.space().say(crate::above::CHANGED);
        }
        row
    }

    /// Resumes what stopped with the machine in one workspace, and says so.
    fn resume_in(&mut self, index: usize) {
        let count = self.list[index].space.revive_all();
        let what = if count == 1 { "session" } else { "sessions" };
        if count > 0 {
            self.list[index]
                .space
                .say(format!("Resumed {count} {what}"));
        }
    }

    /// Stop on an open workspace's card: it closes as its tile's × closes it, asking first
    /// about what's unsaved or running. A question puts the layer away so it can be answered
    /// in that workspace; with nothing to ask the layer stays, over the one it came from.
    fn stop_from_layer(&mut self, index: usize) {
        let from = self.space().root().to_path_buf();
        self.close(index);
        self.settle();
        if self.list.is_empty() {
            return;
        }
        if self.list.get(self.active).is_some_and(|w| w.space.asking()) {
            self.layer = None;
            return;
        }
        if let Some(back) = self.find(&from) {
            self.switch(back);
        }
    }

    /// A press on All projects: a project goes to its workspace, opening it if it isn't open
    /// here, with Compass in the sidebar and the project's Brief in front. Manage is the
    /// layer's; tracking and the rest are Compass's, as the workspace in front has it.
    fn layer_compass(&mut self, hit: crate::compass_view::Hit) {
        use crate::compass_view::Hit as CompassHit;
        let preview = matches!(hit, CompassHit::PreviewBrief(_));
        match hit {
            CompassHit::Open(root, ..) | CompassHit::PreviewBrief(root) => {
                self.layer = None;
                // Desktop owns the workspace list. Show the selected tracked
                // project's existing Compass brief without opening a second
                // hidden workspace inside this PTY.
                if self.space().desktop() {
                    self.space_mut().open_project_compass(root, preview);
                    return;
                }
                let found = self.find(&root).or_else(|| {
                    self.list.iter().position(|w| {
                        w.space
                            .compass()
                            .tracked(w.space.root())
                            .is_some_and(|t| t.folder == root)
                    })
                });
                let at = match found {
                    Some(at) => at,
                    None => self.open(root.clone()),
                };
                self.switch(at);
                self.list[at].space.open_project_compass(root, preview);
            }
            CompassHit::Manage => {
                if let Some(layer) = &mut self.layer {
                    layer.page.managing = !layer.page.managing;
                }
            }
            hit => self.space_mut().use_compass_hit(hit),
        }
    }
}

#[cfg(test)]
#[path = "above_tests.rs"]
mod above_tests;

#[cfg(test)]
#[path = "machine_tests.rs"]
pub(crate) mod machine_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use cellix_agent::{AgentEvent, AgentState, Request};
    use cellix_input::Mods;
    use std::fs;

    /// Two projects side by side, as sibling folders.
    fn projects() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("api-server");
        let second = dir.path().join("infra");
        for root in [&first, &second] {
            fs::create_dir(root).unwrap();
            fs::write(root.join("notes.txt"), "some notes\n").unwrap();
        }
        (dir, first, second)
    }

    /// Whether workspace `index`'s rows can't be seen, as its draws say.
    fn covered(spaces: &Workspaces, index: usize) -> bool {
        let app = spaces.list[index].space.as_local().expect("local");
        app.view.draws.borrow().is_covered()
    }

    /// The screen drawn and presented, as the terminal does.
    fn presented(spaces: &mut Workspaces) {
        screen(spaces);
        let frame = spaces.presented_frame();
        spaces.acknowledge(frame);
    }

    /// Only the workspace the person sees gives its rows time: the one in front, under no
    /// layer or chooser, with the terminal in front. The other, the one under the layer, and
    /// both while Cellix is behind another window can't be seen, from then; the one seen again
    /// gives them time from the frame that shows it (#185, codex-106 3).
    #[test]
    fn only_the_workspace_the_person_sees_gives_its_rows_time() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.switch(0);
        presented(&mut spaces);
        assert_eq!((covered(&spaces, 0), covered(&spaces, 1)), (false, true));
        spaces.switch(1);
        presented(&mut spaces);
        assert_eq!((covered(&spaces, 0), covered(&spaces, 1)), (true, false));
        spaces.show_tab(Tab::Notifications);
        presented(&mut spaces);
        assert_eq!((covered(&spaces, 0), covered(&spaces, 1)), (true, true));
        spaces.layer = None;
        presented(&mut spaces);
        assert_eq!((covered(&spaces, 0), covered(&spaces, 1)), (true, false));
        spaces.set_focused(false);
        assert!(covered(&spaces, 1), "behind: at once, before any frame");
        spaces.came_back();
        presented(&mut spaces);
        assert_eq!((covered(&spaces, 0), covered(&spaces, 1)), (true, false));
    }

    /// Only a real return, as the terminal's read says one (`used`), shows the workspace again:
    /// not the wheel over it, a mouse button let go, nor a key where the terminal says when it
    /// comes back (#185, codex-106 4).
    #[test]
    fn only_a_real_return_shows_the_workspace_again() {
        let (_dir, first, _) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.came_back();
        presented(&mut spaces);
        assert!(!covered(&spaces, 0));
        spaces.set_focused(false);
        assert!(covered(&spaces, 0));
        for kind in [MouseKind::ScrollDown, MouseKind::Up] {
            spaces.handle(Event::Mouse(MouseEvent {
                kind,
                x: 30,
                y: 5,
                fine_x: 30.5,
                fine_y: 5.5,
                mods: Mods::default(),
            }));
            presented(&mut spaces);
            assert!(covered(&spaces, 0), "{kind:?} isn't a return");
        }
        spaces.used(false);
        presented(&mut spaces);
        assert!(
            covered(&spaces, 0),
            "a key isn't, where the terminal says when it's back"
        );
        spaces.used(true);
        presented(&mut spaces);
        assert!(!covered(&spaces, 0), "a press is");
    }

    fn spaces() -> Workspaces {
        let start: Starter = Box::new(|root, size| Workspace {
            space: App::new(root, size).into(),
            server: None,
        });
        Workspaces::new((100, 30), "dev-box".to_string(), start)
    }

    fn screen(spaces: &Workspaces) -> Grid {
        let (width, height) = spaces.size();
        let mut grid = Grid::new(width, height, spaces.app().background());
        spaces.draw(&mut grid);
        spaces.written();
        grid
    }

    fn bar(spaces: &Workspaces) -> String {
        screen(spaces).row_text(spaces.size().1 - 1)
    }

    /// A Cellix left open on a folder, in tmux or behind a dropped SSH link, answered the
    /// agents of the one the person had in front: their file opened in it, out of sight, and
    /// their replies found no such comment. The one opened later takes the folder's agents;
    /// the older says so, and takes them back once the newer closes.
    #[test]
    #[cfg(unix)]
    fn a_workspace_gives_its_agents_to_a_cellix_opened_later_and_takes_them_back() {
        let (_dir, first, _) = projects();
        let start: Starter = Box::new(|root, size| {
            let app = App::new(root, size);
            let server = cellix_agent::start(app.workspace.root(), app.comments.clone()).ok();
            Workspace {
                space: app.into(),
                server,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), start);
        spaces.open(first);
        let root = spaces.app().workspace.root().to_path_buf();
        assert!(spaces.list[0].server.as_ref().is_some_and(|s| !s.lost()));
        let look = |spaces: &mut Workspaces| {
            spaces.agents_look = Instant::now() - AGENTS_LOOK;
            spaces.poll();
        };
        look(&mut spaces);
        assert!(
            !spaces.app().agents_elsewhere,
            "nothing to say while it serves"
        );

        // Another Cellix opens the folder.
        let newer = cellix_agent::take_over(&root, Default::default()).unwrap();
        look(&mut spaces);
        assert!(spaces.app().agents_elsewhere);
        let text = screen(&spaces).text();
        assert!(text.contains("Another Cellix opened this folder"), "{text}");
        // It's said once, and the newer keeps the folder while it's open.
        spaces.app().say("");
        look(&mut spaces);
        assert!(!screen(&spaces).text().contains("Another Cellix"));
        assert!(spaces.list[0].server.as_ref().is_some_and(|s| s.lost()));
        assert!(!newer.lost());

        // Closed, it gives the folder back.
        drop(newer);
        look(&mut spaces);
        assert!(!spaces.app().agents_elsewhere);
        assert!(spaces.list[0].server.as_ref().is_some_and(|s| !s.lost()));
        let text = screen(&spaces).text();
        assert!(text.contains("reach this one again"), "{text}");
        assert!(cellix_agent::socket_path(&root).exists());
    }

    /// A tile has the marks a tab has and only those: a green dot for a finished turn, where
    /// it had a check, and none where a tab has none, idle, empty or stopped, where it had a
    /// dark dot, a ring and a square. The first screen shows the same marks, a spinner where
    /// it had a still dot, and Open and Quit as the buttons every screen has, not words.
    #[test]
    fn a_tile_and_the_first_screen_have_the_tabs_marks_and_the_shared_buttons() {
        use cellix_render::{FontMeasure, Paint, UNIT};
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.handle(Event::Resize(140, 30));
        spaces
            .app_mut()
            .set_measure(Rc::new(FontMeasure::new(17, 36)));
        let theme = *spaces.theme();
        let foot = i32::from(spaces.size().1 - 1) * UNIT - UNIT / 2;
        let marks = |spaces: &Workspaces| -> Vec<(Rgb, bool)> {
            let grid = screen(spaces);
            let found = grid.paint.iter().filter_map(|p| match p {
                Paint::Spinner {
                    bounds,
                    color,
                    step,
                } if bounds.y > foot => Some((*color, step.is_some())),
                // The check and the square tiles had; a tile's × and the status bar's icons
                // aren't marks.
                Paint::Icon {
                    bounds,
                    color,
                    icon: Icon::Check | Icon::Stop,
                } if bounds.y > foot => Some((*color, false)),
                _ => None,
            });
            found.collect()
        };
        // Nothing running: no mark on either tile, nor a letter standing for one.
        assert!(marks(&spaces).is_empty(), "nothing to say");
        let row = bar(&spaces);
        for letter in ['○', '✓', '■'] {
            assert!(!row.contains(letter), "{row}");
        }
        // Behind, a finished turn: the green dot a tab has, still. Its agent has a tab there:
        // one outside Cellix isn't counted.
        let behind = 1 - spaces.active;
        spaces.list[behind].space.tab_for("Claude Code", "s1");
        spaces.list[behind]
            .space
            .serve(event(AgentState::Working, "Working"));
        spaces.list[behind]
            .space
            .serve(event(AgentState::Idle, "Finished"));
        assert_eq!(marks(&spaces), [(theme.git_added, false)]);

        // The first screen: the working one's spinner, and Open filled and Quit quiet.
        spaces.list[behind]
            .space
            .serve(event(AgentState::Working, "Working"));
        spaces.choosing = true;
        spaces.fit();
        let grid = screen(&spaces);
        let turning = grid.paint.iter().any(
            |p| matches!(p, Paint::Spinner { color, step: Some(_), .. } if *color == theme.accent),
        );
        assert!(turning, "a spinner for the one at work");
        let y = spaces.open_all_row();
        let on_row = |fill: Rgb| {
            grid.paint.iter().any(|p| {
                matches!(p, Paint::Panel { bounds, fill: Some(f), .. }
                    if *f == fill && bounds.y / UNIT == i32::from(y))
            })
        };
        assert!(on_row(theme.button), "Open, filled");
        let base = theme.text.bg;
        assert!(on_row(theme.secondary(base, false)), "Quit, quiet");
    }

    /// Comments that couldn't go into the file another program waits on are still in what Cellix
    /// ends with when another folder was opened beside it, which waits for nobody (#309).
    #[test]
    fn a_waited_files_words_outlive_another_workspaces_end() {
        use cellix_input::{Command, Key, KeyEvent};
        let (_dir, first, second) = projects();
        let start: Starter = Box::new(|root, size| {
            let mut app = App::new(root, size);
            app.edit_for_another();
            Workspace {
                space: app.into(),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), start);
        let file = first.join("waited.md");
        std::fs::write(&file, "# Doc\n").unwrap();
        spaces.open(first);
        spaces.space_mut().open(&file).unwrap();
        spaces.space_mut().keep_keys_in_file();
        spaces.space_mut().set_wait_file(file.clone());
        spaces.space_mut().run(Command::AddComment);
        for c in "lost words".chars() {
            spaces.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        spaces.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        spaces.active = spaces.open(second);
        assert!(!spaces.space().waits_for_another());
        std::fs::remove_file(&file).unwrap();
        spaces.active = 0;
        spaces.space_mut().run(Command::Quit);
        spaces.settle();
        assert!(spaces.quit && spaces.list.is_empty());
        let ended = std::mem::replace(&mut spaces.unwritten, Ok(()));
        let said = ended.unwrap_err().to_string();
        assert!(said.contains("- Line 1: lost words"), "{said}");
    }

    /// An app can't see the other workspaces, and its palette offers Next Workspace only
    /// when there's one to go to: it's told how many the window holds.
    #[test]
    fn an_app_is_told_how_many_workspaces_the_window_holds() {
        use cellix_input::{Command, Key, KeyEvent};
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        assert_eq!(spaces.app().view.workspaces, 1);
        assert!(!spaces.app().can_run(Command::NextWorkspace));
        spaces.open(second);
        spaces.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        assert_eq!(spaces.app().view.workspaces, 2);
        assert!(spaces.app().can_run(Command::PreviousWorkspace));
    }

    /// Where `text` starts on row `y`, in cells.
    fn spot(grid: &Grid, y: u16, text: &str) -> (u16, u16) {
        let row = grid.row_text(y);
        let at = row
            .find(text)
            .unwrap_or_else(|| panic!("no {text} in {row:?}"));
        (row[..at].chars().count() as u16, y)
    }

    fn click(spaces: &mut Workspaces, kind: MouseKind, (x, y): (u16, u16)) {
        spaces.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }

    fn type_text(spaces: &mut Workspaces, text: &str) {
        for c in text.chars() {
            spaces.handle(Event::Key(KeyEvent {
                key: Key::Char(c),
                mods: Mods::default(),
            }));
        }
    }

    fn key(spaces: &mut Workspaces, key: Key, mods: Mods) {
        spaces.handle(Event::Key(KeyEvent { key, mods }));
    }

    fn event(state: AgentState, detail: &str) -> Request {
        Request::Agent(AgentEvent {
            session: "s1".to_string(),
            agent: "Claude Code".to_string(),
            state,
            detail: detail.to_string(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        })
    }

    /// The bar keeps air under it at the window's edge, as it's drawn with pixels, and stays
    /// in its own row.
    #[test]
    fn the_bar_leaves_air_at_the_windows_edge() {
        let (_dir, first, _) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        let grid = screen(&spaces);
        let row = f32::from(spaces.size().1 - 1);
        let unit = cellix_render::UNIT as f32;
        let tint = spaces.theme().tint;
        let chip = grid
            .paint
            .iter()
            .find_map(|p| match p {
                cellix_render::Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if *fill == tint && bounds.y as f32 >= (row - 1.0) * unit => Some(*bounds),
                _ => None,
            })
            .expect("the open workspace's chip");
        let (top, bottom) = (chip.y as f32 / unit, (chip.y + chip.h) as f32 / unit);
        assert!(top >= row, "within its row: {top} {row}");
        // 8 px where a row is 36, which is the least anything keeps from an edge. It was a
        // third of a row while the chips were two thirds of one; they're three quarters now,
        // for words of 12 pt.
        let air = (row + 1.0 - bottom) * 36.0;
        assert!(air >= 8.0, "air under it: {air} px");
    }

    #[test]
    fn a_tile_says_how_full_its_agents_context_is() {
        let (dir, first, _) = projects();
        let log = dir.path().join("session.jsonl");
        fs::write(&log, crate::transcript::tests::CLAUDE).unwrap();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.app_mut().start_stand_in("Claude Code", "sleep 30");
        let Request::Agent(mut said) = event(AgentState::Working, "Working") else {
            unreachable!()
        };
        said.session = "abc-123".into();
        said.transcript = log.display().to_string();
        spaces.app_mut().serve(Request::Agent(said));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !bar(&spaces).contains("working · 8%") {
            assert!(std::time::Instant::now() < deadline, "{}", bar(&spaces));
            spaces.handle(Event::Tick);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Settings are the window's, over every workspace, so their button is on the foot with
    /// the bell and Quit wherever the foot is laid out: on the one row the workspaces share
    /// with the status bar, and on the status bar's row over the workspaces' own where the
    /// window is too narrow for one. A press on it opens Settings in the workspace in front.
    #[test]
    fn settings_stand_on_the_foot_in_one_row_and_in_two() {
        let (_dir, first, second) = projects();
        let gear = crate::app::SETTINGS_MARK;
        for (width, one) in [(170, true), (90, false)] {
            let mut spaces = spaces();
            spaces.open(first.clone());
            spaces.open(second.clone());
            spaces.handle(Event::Resize(width, 30));
            assert_eq!(spaces.one_bar(), one, "at {width}");
            // The status bar's row: the last, or the one over the workspaces'.
            let y = if one { 29 } else { 28 };
            let grid = screen(&spaces);
            let row = grid.row_text(y);
            let found = row
                .find(gear)
                .unwrap_or_else(|| panic!("no gear at {width}: {row}"));
            let x = row[..found].chars().count() as u16;
            let after = &row[found..];
            assert!(after.trim_end().ends_with("Quit"), "before Quit: {row}");
            let (bell, _) = spaces.app().status_bell().expect("a bell");
            assert!(bell < x, "after the bell: {row}");
            if !one {
                assert!(
                    !grid.row_text(29).contains(gear),
                    "not in the workspaces' row"
                );
            }
            click(&mut spaces, MouseKind::Left, (x, y));
            click(&mut spaces, MouseKind::Up, (x, y));
            let text = screen(&spaces).text();
            assert!(
                text.contains("Appearance"),
                "Settings opened at {width}: {text}"
            );
        }
    }

    /// One bar at the foot, where both fit. The workspaces lead the status bar's own row, what
    /// the status bar says follows them, and the machine's name stands before the bell. A
    /// press on a workspace is the bar's and one on the rest of the row is the status bar's.
    /// With pictures the workspace in front is in the accent. A window too narrow for both
    /// gives the bar a row of its own again.
    #[test]
    fn the_workspaces_lead_the_status_bars_own_row() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.handle(Event::Resize(170, 30));
        assert!(spaces.one_bar());
        let (lead, tail) = spaces.shared();
        assert!(lead > 0 && tail > 0, "{lead} {tail}");
        assert_eq!(
            spaces.app().view.status_room.get(),
            (lead, tail),
            "the app is told"
        );
        let row = bar(&spaces);
        let at = |text: &str| {
            let found = row
                .find(text)
                .unwrap_or_else(|| panic!("no {text} in {row}"));
            row[..found].chars().count() as u16
        };
        let (bell, _) = spaces.app().status_bell().expect("a bell");
        assert!(
            at("api-server") < at("infra") && at("infra") < lead,
            "{row}"
        );
        assert!(
            at("Ctrl+P") >= lead,
            "the status bar's words start after them: {row}"
        );
        // Before the bar's own items at its right end: Workspaces', then the bell.
        let items = spaces.app().status_tail().expect("the bar's items");
        assert!(items < bell, "{row}");
        assert!(
            at("dev-box") + 7 <= items,
            "the machine's name, before the bar's items: {row}"
        );
        assert!(
            at("dev-box") >= items - tail - 1,
            "in the room kept for it: {row}"
        );
        // A press on the bell is the status bar's, and one on a workspace is the bar's.
        assert_eq!(spaces.active, 0);
        click(&mut spaces, MouseKind::Left, (bell + 1, 29));
        assert!(spaces.hover.is_none(), "the bar didn't take it");
        assert_eq!(spaces.active, 0);
        click(&mut spaces, MouseKind::Left, (at("infra"), 29));
        assert_eq!(spaces.active, 1, "a press on a workspace switches to it");
        assert!(spaces.hover.is_some());
        // With pictures the one in front is in the accent, as a chip in the last row.
        let measure: Rc<dyn Measure> = Rc::new(cellix_render::FontMeasure::new(17, 37));
        for workspace in &mut spaces.list {
            workspace.space.set_measure(measure.clone());
        }
        spaces.handle(Event::Tick);
        assert!(spaces.one_bar(), "still, with words measured");
        let grid = screen(&spaces);
        let accent = spaces.theme().accent;
        let last = 29 * cellix_render::UNIT;
        let chips = grid.paint.iter().filter(|p| {
            matches!(p, cellix_render::Paint::Panel { bounds, fill: Some(fill), .. }
                if *fill == accent && bounds.y >= last - cellix_render::UNIT / 2 && bounds.w > 4 * cellix_render::UNIT)
        });
        assert_eq!(chips.count(), 1, "one workspace is in front");
        // Too narrow for both, the bar has a row of its own and the status bar all of its.
        spaces.handle(Event::Resize(90, 30));
        assert!(!spaces.one_bar());
        assert_eq!(spaces.shared(), (0, 0));
        assert_eq!(spaces.app().size(), (90, 29));
        let _ = screen(&spaces);
        assert_eq!(spaces.app().view.status_room.get(), (0, 0));
    }

    /// The status bar's words come before the workspaces': wherever a language server's wait
    /// and the file's details wouldn't all fit beside the tiles, the tiles take a row of their
    /// own, where New Workspace has its words, and wherever they share the status bar's, none
    /// of its words is left out. Narrower once agents outside Cellix weren't counted, the
    /// tiles had the row by the 72 columns kept for a message, with Resume and the bell not
    /// counted, and "Spaces: 4" went while rust-analyzer fetched (the review of `next` before
    /// 0.11.1, finding 6). The rows are the same with the wait and without it.
    #[test]
    fn the_status_bars_words_come_before_the_workspaces_row() {
        use cellix_render::{CellMeasure, FontMeasure, Paint, UNIT};
        let (_dir, first, second) = projects();
        fs::write(first.join("queue.rs"), "fn main() {\n    let x = 1;\n}\n").unwrap();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.open(second);
        spaces.active = 0;
        spaces.app_mut().open(&first.join("queue.rs")).unwrap();
        let painted: Rc<dyn Measure> = Rc::new(FontMeasure::new(17, 37));
        let cells: Rc<dyn Measure> = Rc::new(CellMeasure);
        for measure in [painted, cells] {
            for workspace in &mut spaces.list {
                workspace.space.set_measure(measure.clone());
            }
            let (mut shared, mut own) = (0, 0);
            for width in (100..=240).step_by(4) {
                spaces.handle(Event::Resize(width, 30));
                spaces.app_mut().source_settled_for_test();
                let quiet = spaces.one_bar();
                spaces.app_mut().fetching_for_test();
                let one = spaces.one_bar();
                assert_eq!(one, quiet, "{width}: the rows change with the wait");
                let grid = screen(&spaces);
                // What's drawn on the foot's rows, painted or in cells.
                let foot = if one { 29 } else { 28 };
                let words: Vec<String> = if measure.in_cells() {
                    vec![grid.row_text(foot), grid.row_text(29)]
                } else {
                    (grid.paint.iter())
                        .filter_map(|paint| match paint {
                            // Words on the foot are lifted or lowered within their rows.
                            Paint::Text { y, text, .. }
                                if *y >= i32::from(foot) * UNIT - UNIT / 2 =>
                            {
                                Some(text.clone())
                            }
                            _ => None,
                        })
                        .collect()
                };
                let said = |what: &str| words.iter().any(|w| w.contains(what));
                assert!(said("rust-analyzer: fetching"), "{width}: {words:?}");
                assert!(said("Spaces: 4"), "{width}: one bar {one}: {words:?}");
                if one {
                    shared += 1;
                } else {
                    own += 1;
                    assert!(said("New Workspace"), "{width}: {words:?}");
                }
            }
            assert!(shared > 0 && own > 0, "both are seen: {shared} {own}");
        }
    }

    /// Where the bar has a row of its own under the status bar, the grid says its foot is two
    /// rows, so a backend with pixels left under them stands both evenly in what's there.
    /// Sharing the status bar's row it's one, and so is the first screen's.
    #[test]
    fn a_bar_with_a_row_of_its_own_makes_a_foot_of_two_rows() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.handle(Event::Resize(170, 30));
        assert!(spaces.one_bar());
        assert_eq!(screen(&spaces).foot, 1, "one bar is one row");
        spaces.handle(Event::Resize(90, 30));
        assert!(!spaces.one_bar());
        let grid = screen(&spaces);
        assert_eq!(grid.foot, 2, "the status bar's row and the workspaces'");
        assert!(
            grid.row_text(29).contains("New Workspace"),
            "{}",
            grid.row_text(29)
        );
        spaces.choosing = true;
        assert_eq!(
            screen(&spaces).foot,
            1,
            "the first screen has one row there"
        );
    }

    /// On rows with room, the two rows of a foot stand as a pair: the status bar's words a
    /// little lower in their row and the workspaces a little higher in theirs. The rows are
    /// evenly apart, but less of the status bar's row is drawn on than of a chip's, and with
    /// both in the middle of their rows there was more between the two than round them. The
    /// tip over New Workspace stands at the top of its row, with its shadow inside it.
    #[test]
    fn the_two_rows_of_a_foot_stand_as_a_pair() {
        use cellix_render::{FontMeasure, Paint, UNIT, units};
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.handle(Event::Resize(90, 30));
        spaces.app_mut().set_branch("main");
        let tall: Rc<dyn Measure> = Rc::new(FontMeasure::new(17, 50).with_type_row(36));
        for workspace in &mut spaces.list {
            workspace.space.set_measure(tall.clone());
        }
        spaces.handle(Event::Tick);
        assert!(!spaces.one_bar());
        let (status, bar) = (28 * UNIT, 29 * UNIT);
        let near = |y: i32, row: i32| (y - row).abs() < UNIT / 2;
        let places = |spaces: &Workspaces| {
            let grid = screen(spaces);
            let accent = spaces.theme().accent;
            let chip = grid.paint.iter().find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if *fill == accent && near(bounds.y, bar) => Some(bounds.y - bar),
                _ => None,
            });
            let word = grid.paint.iter().find_map(|p| match p {
                Paint::Text { text, y, .. } if text == "main" && near(*y, status) => {
                    Some(*y - status)
                }
                _ => None,
            });
            (chip.expect("a chip"), word.expect("the branch"))
        };
        let (chip, word) = places(&spaces);
        assert_eq!(
            chip,
            units(spaces.chip_inset()) - units(PAIR.1),
            "the chips, higher"
        );
        assert_eq!(word, units(PAIR.0), "the status bar's words, lower");
        // The tip over the button, on the status bar's row: at its top, and kept to it.
        let (start, _) = spaces.new_button();
        spaces.handle(Event::Mouse(MouseEvent {
            kind: MouseKind::Move,
            x: start as u16 + 1,
            y: 29,
            fine_x: start + 1.5,
            fine_y: 29.5,
            mods: Mods::default(),
        }));
        let grid = screen(&spaces);
        let shadowed = |p: &Paint| matches!(p, Paint::Panel { shadow: true, .. });
        let tip = grid.paint.iter().find_map(|p| match p {
            Paint::Panel {
                shadow: true,
                bounds,
                ..
            } => Some(bounds.y - status),
            _ => None,
        });
        // Drawn exactly where it's placed (`Grid::exact_popup`), from the row's top.
        assert_eq!(tip, Some(0), "at the top of the status bar's row");
        assert!(grid.paint_on_row(28).any(shadowed));
        assert!(
            !grid.paint_on_row(27).any(shadowed),
            "not on the sheet's row"
        );
        assert!(!grid.paint_on_row(29).any(shadowed), "nor on the bar's");
        // The tip isn't moved with the pair: the chips under it are where they were.
        assert_eq!(
            places(&spaces).0,
            units(spaces.chip_inset()) - units(PAIR.1)
        );
        // Sharing the status bar's row there's one row and nothing to pair.
        spaces.handle(Event::Resize(140, 30));
        assert!(spaces.one_bar());
        let grid = screen(&spaces);
        let accent = spaces.theme().accent;
        let chip = grid.paint.iter().find_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == accent && near(bounds.y, bar) => Some(bounds.y - bar),
            _ => None,
        });
        assert_eq!(chip, Some(units(spaces.chip_inset())));
    }

    /// Every chip in the window's foot is one height where a row has room: the workspaces'
    /// tiles, as the status bar's items at its right end are, here the bell's under the
    /// pointer, on Desktop's rows, in a foot of two rows and of one (#159). The tiles stood
    /// 41 px tall beside the right end's 44.
    #[test]
    fn every_chip_in_the_foot_is_one_height() {
        use cellix_render::{FontMeasure, Paint, UNIT};
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.app_mut().set_branch("main");
        let desktop: Rc<dyn Measure> = Rc::new(FontMeasure::new(17, 54).with_type_row(36));
        for workspace in &mut spaces.list {
            workspace.space.set_measure(desktop.clone());
        }
        for (wide, one_bar) in [(90, false), (170, true)] {
            spaces.handle(Event::Resize(wide, 30));
            spaces.handle(Event::Tick);
            assert_eq!(spaces.one_bar(), one_bar, "{wide} columns");
            let status = if one_bar { 29 } else { 28 };
            let (from, to) = (spaces.app_mut().end_items())
                .and_then(|end| end.bell)
                .expect("the bell");
            let middle = (from + to) / 2.0;
            spaces.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Move,
                x: middle as u16,
                y: status,
                fine_x: middle,
                fine_y: f32::from(status) + 0.5,
                mods: Mods::default(),
            }));
            let grid = screen(&spaces);
            let accent = spaces.theme().accent;
            let on_row = |y: i32, row: u16| (y - i32::from(row) * UNIT).abs() < UNIT / 2;
            let tile = grid.paint.iter().find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if *fill == accent && on_row(bounds.y, 29) => Some(bounds.h),
                _ => None,
            });
            let x = (middle * UNIT as f32) as i32;
            let bell = grid.paint.iter().find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if *fill != accent
                    && on_row(bounds.y, status)
                    && bounds.x <= x
                    && x < bounds.x + bounds.w =>
                {
                    Some(bounds.h)
                }
                _ => None,
            });
            let (tile, bell) = (tile.expect("a tile"), bell.expect("the bell's chip"));
            assert_eq!(
                tile, bell,
                "{wide} columns: the tile and the bell's chip, in units"
            );
        }
    }

    /// Where the workspaces share the status bar's row, the tip over the button that opens one
    /// stays in that row: over it is the page, whose last row, an edit in it too, would count as
    /// shown under a tip its workspace never drew (codex-review on ada17e45f, 4).
    #[test]
    fn the_new_workspace_tip_covers_nothing_of_the_page() {
        use cellix_render::{FontMeasure, Paint};
        let measures: [Rc<dyn Measure>; 2] = [
            Rc::new(FontMeasure::new(10, 20)),
            Rc::new(FontMeasure::new(17, 54).with_type_row(36)),
        ];
        for measure in measures {
            let (_dir, first, second) = projects();
            let mut spaces = spaces();
            spaces.open(first);
            spaces.open(second);
            for workspace in &mut spaces.list {
                workspace.space.set_measure(measure.clone());
            }
            spaces.handle(Event::Resize(160, 30));
            assert!(spaces.one_bar());
            let page = |grid: &Grid| -> Vec<String> {
                (0..29)
                    .map(|row| {
                        let paint: Vec<_> = grid.paint_on_row(row).collect();
                        format!("{} {paint:?}", grid.row_text(row))
                    })
                    .collect()
            };
            let before = page(&screen(&spaces));
            let (start, _) = spaces.new_button();
            spaces.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Move,
                x: start as u16 + 1,
                y: 29,
                fine_x: start + 1.5,
                fine_y: 29.5,
                mods: Mods::default(),
            }));
            let grid = screen(&spaces);
            let of_tip = |p: &Paint| match p {
                Paint::Panel { shadow, .. } => *shadow,
                Paint::Text { text, .. } => text == NEW_WORKSPACE_TIP,
                _ => false,
            };
            assert_eq!(grid.paint_on_row(29).filter(|p| of_tip(p)).count(), 2);
            for (row, (now, before)) in page(&grid).iter().zip(&before).enumerate() {
                assert_eq!(now, before, "on row {row}");
            }
        }
    }

    /// New Workspace is a quiet button, as every action that isn't the main one is, and a step
    /// further off the bar under the pointer. It took a picked row's wash, and a menu's hover
    /// under the pointer, which on the frame were 1.07 to 1 apart.
    #[test]
    fn new_workspace_is_a_quiet_button_that_shows_the_pointer() {
        use cellix_render::Paint;
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.handle(Event::Resize(90, 30));
        let (start, _) = spaces.new_button();
        let chip = |spaces: &Workspaces| {
            let at = cellix_render::units(start);
            let grid = screen(spaces);
            let fills = grid.paint_on_row(29).filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if bounds.x == at => Some(*fill),
                _ => None,
            });
            let fill = fills.last().expect("New Workspace's chip");
            if spaces.measure().in_cells() {
                assert_eq!(grid.cell(start as u16 + 1, 29).style.bg, fill);
            }
            fill
        };
        let theme = *spaces.theme();
        let bar = theme.workspaces.bg;
        assert_eq!(chip(&spaces), theme.secondary(bar, false), "at rest");
        spaces.handle(Event::Mouse(MouseEvent {
            kind: MouseKind::Move,
            x: start as u16 + 1,
            y: 29,
            fine_x: start + 1.5,
            fine_y: 29.5,
            mods: Mods::default(),
        }));
        assert_eq!(chip(&spaces), theme.secondary(bar, true), "pointed at");
    }

    /// The pointer is a hand over what a press on the bar acts on, a workspace's tile, New
    /// Workspace and Resume, as over the status bar's own items: the bar takes the move there,
    /// so the workspace in front kept saying what was under the pointer before it, the bar
    /// over the text in a file. Between them it's the arrow, and off the bar the workspace's
    /// own again.
    #[test]
    fn the_pointer_is_a_hand_over_the_bars_tiles() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.open(second);
        spaces.handle(Event::Resize(90, 30));
        spaces.app_mut().open(&first.join("notes.txt")).ok();
        let moved = |spaces: &mut Workspaces, x: f32, y: u16| {
            spaces.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Move,
                x: x as u16,
                y,
                fine_x: x + 0.5,
                fine_y: f32::from(y) + 0.5,
                mods: Mods::default(),
            }));
            spaces.pointer()
        };
        // In the file, right of the sidebar and under the tabs.
        let code = (60.0, 6);
        assert_eq!(moved(&mut spaces, code.0, code.1), "text", "over the file");
        let y = spaces.size().1 - 1;
        let (spans, _) = spaces.spans();
        let tile = spans[0].start + 1.0;
        assert_eq!(moved(&mut spaces, tile, y), "pointer", "a workspace's tile");
        let (new, _) = spaces.new_button();
        assert_eq!(moved(&mut spaces, new + 1.0, y), "pointer", "New Workspace");
        let between = (spans[1].end + new) / 2.0;
        assert!(
            spaces
                .bar_hit(&MouseEvent {
                    kind: MouseKind::Move,
                    x: between as u16,
                    y,
                    fine_x: between + 0.5,
                    fine_y: f32::from(y) + 0.5,
                    mods: Mods::default(),
                })
                .is_none()
        );
        assert_eq!(moved(&mut spaces, between, y), "default", "between them");
        assert_eq!(
            moved(&mut spaces, code.0, code.1),
            "text",
            "the file's again"
        );
    }

    /// A worktree made for an agent opens as a workspace of its own, in front, with the
    /// agent picked started in its side pane.
    #[cfg(unix)]
    #[test]
    fn a_folder_opens_as_a_workspace_with_an_agent_started_in_it() {
        let (dir, first, second) = projects();
        let fake = dir.path().join("fake-agent");
        crate::test_program::write_program(&fake, "#!/bin/sh\nsleep 9\n").unwrap();
        let program = fake.display().to_string();
        let start: Starter = Box::new(move |root, size| {
            let mut app = App::new(root, size);
            app.stand_in_for_agents(&program);
            Workspace {
                space: app.into(),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), start);
        spaces.open(first.clone());
        let request = WorkspaceRequest::OpenAndStart(second.clone(), "codex".into());
        spaces.app_mut().workspace_request = Some(request);
        spaces.settle();
        assert_eq!(spaces.list.len(), 2);
        assert_eq!(spaces.app().workspace.root(), second, "in front");
        assert!(spaces.app().has_session(), "with the agent started");
        assert!(
            !spaces.list[0].space.has_session(),
            "and nothing in the first"
        );
    }

    fn narrow_agents(width: u16) -> Workspaces {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.app_mut().open(&first.join("notes.txt")).unwrap();
        spaces.handle(Event::Resize(width, 44));
        spaces.open(second);
        spaces.app_mut().tab_for("Codex", "s2");
        spaces.app_mut().tab_for("Claude Code", "s1");
        spaces
            .app_mut()
            .serve(event(AgentState::NeedsYou, "Allow?"));
        spaces.app_mut().run(Command::Layout(2));
        spaces
    }

    #[test]
    fn narrow_agents_list_keeps_names_apart_from_what_follows() {
        for width in [96, 100, 110] {
            let spaces = narrow_agents(width);
            let grid = screen(&spaces);
            let rail = spaces.app().agents_rail();
            let rows: Vec<String> = (0..10)
                .map(|y| {
                    grid.row_text(y)
                        .chars()
                        .take(usize::from(rail))
                        .collect::<String>()
                })
                .collect();
            let all = rows.join("\n");
            assert!(!all.contains("AGENTSby"), "title and order touch: {all}");
            assert!(rows.iter().any(|r| r.contains("AGENTS")), "{all}");
            for row in rows.iter().filter(|r| r.contains("<1m")) {
                // The time is whole, after a space, and nothing is left of a name under it.
                assert!(row.contains(" <1m"), "{row:?}");
                assert!(!row.contains("m<"), "{row:?}");
                assert!(!row.contains("1mv"), "{row:?}");
            }
            let top = grid.row_text(0);
            assert!(top.contains("notes.txt"), "the file's name is whole: {top}");
        }
    }

    #[test]
    fn narrow_status_bar_never_cuts_that_an_agent_needs_you() {
        for (width, painted) in [
            (120, false),
            (96, false),
            (80, false),
            (70, false),
            (96, true),
            (120, true),
            (80, true),
        ] {
            let mut spaces = narrow_agents(width);
            if painted {
                spaces
                    .app_mut()
                    .set_measure(Rc::new(cellix_render::FontMeasure::new(17, 36)));
            }
            // The foot is the app's own last row, over the bar of workspaces.
            let grid = screen(&spaces);
            let height = spaces.size().1;
            // Painted, the cells hold the whole words whatever shows: what's said is what the
            // bar paints.
            let bar = (height - 3..height)
                .map(|y| {
                    if painted {
                        grid.paint_on_row(y)
                            .filter_map(|p| match p {
                                cellix_render::Paint::Text { text, .. } => Some(text.clone()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join(" | ")
                    } else {
                        grid.row_text(y)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert!(!bar.contains("agen…"), "cut at {width}: {bar}");
            assert!(
                bar.contains("An agent needs you (1)") || bar.contains("1 needs you"),
                "said at {width}: {bar}"
            );
            if width >= 96 {
                assert!(
                    bar.contains("An agent needs you (1)"),
                    "whole at {width}: {bar}"
                );
                assert!(!bar.contains("rust-analyzer"), "{bar}");
            }
        }
    }

    /// In the agents layout's list a press on a lead's chevron folds its helpers away under
    /// it, with how many there are, and leaves what the panes show alone; a press on the rest
    /// of its row opens it as ever (#250).
    #[test]
    fn a_leads_chevron_in_the_layouts_list_folds_its_helpers() {
        let (_dir, first, _) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.handle(Event::Resize(184, 44));
        spaces.app_mut().team_member_for_test("lead", None);
        spaces.app_mut().team_member_for_test("gate", Some("lead"));
        spaces.app_mut().team_member_for_test("ports", Some("lead"));
        spaces.app_mut().team_member_for_test("other", None);
        spaces.app_mut().run(Command::Layout(2));
        let names = |spaces: &Workspaces| -> Vec<String> {
            let rows = spaces.layout_rows().into_iter();
            rows.filter_map(|row| match row {
                LayoutRow::Agent(_, a, _) => Some(a.name.clone()),
                _ => None,
            })
            .collect()
        };
        let chevron = |spaces: &Workspaces| {
            screen(spaces);
            let folds = spaces.folds.borrow();
            assert_eq!(folds.len(), 1, "{folds:?}");
            (folds[0].0.x + 1, folds[0].0.y)
        };
        assert_eq!(&names(&spaces)[..3], ["lead", "gate", "ports"]);
        // Whose terminal the panes have in front.
        let front = |spaces: &Workspaces| -> Vec<String> {
            let rows = spaces.app().agent_rows().into_iter();
            rows.filter(|row| spaces.app().layout_session_active(&row.session))
                .map(|row| row.name)
                .collect()
        };
        let shown = front(&spaces);
        let at = chevron(&spaces);
        assert!(screen(&spaces).row_text(at.1).contains("lead ▾"));
        click(&mut spaces, MouseKind::Left, at);
        assert_eq!(names(&spaces)[0], "lead");
        assert!(!names(&spaces).iter().any(|n| n == "gate" || n == "ports"));
        assert_eq!(front(&spaces), shown, "nothing was opened");
        let at = chevron(&spaces);
        let row = screen(&spaces).row_text(at.1);
        assert!(row.contains("lead ▸ 2"), "{row}");
        click(&mut spaces, MouseKind::Left, at);
        assert_eq!(&names(&spaces)[..3], ["lead", "gate", "ports"]);
    }

    /// In the layout's list, on rows taller than the terminal's line, a lead's bar stands in
    /// about six tenths of its row and is wide enough to read as a colour, and the pill of one
    /// that asks keeps clear of the fill of the row it stands on (#250, the pictures' review).
    #[test]
    fn a_leads_bar_and_pill_keep_their_size_in_a_tall_row() {
        use cellix_render::{FontMeasure, Paint, UNIT, inset, stood};
        let (wide, row, line) = (19.0, 56.0, 40.0);
        let measure = FontMeasure::new(19, 56).with_type_row(40);
        let theme = Theme::default();
        let agent = crate::agents::Row {
            ago: None,
            icon: Icon::AgentClaude,
            name: "claude-1".into(),
            urgency: crate::agents::Urgency::NeedsYou,
            since: Some(Instant::now()),
            detail: String::new(),
            session: "s1".into(),
            family: crate::agents::Family {
                leads: Some(0),
                folded: Some(true),
                ..Default::default()
            },
            parent: None,
            usage: None,
            warn: false,
            title: String::new(),
        };
        let mut grid = Grid::new(40, 3, theme.activity);
        grid.roomy = true;
        paint_rail_agent(
            &mut grid,
            (1, 38),
            (&agent, &[], false),
            Some(2),
            &theme,
            &measure,
        );
        let panel = |colour: Rgb| {
            grid.paint.iter().find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    inset: held,
                    radius,
                    ..
                } if *fill == colour => {
                    let place = if *held { inset } else { stood };
                    let (top, tall) = place(bounds.y, bounds.h, row, line);
                    let round = f32::from(*radius) * line / 100.0;
                    assert!(round <= tall / 2.0 + 0.1, "{round} px corners on {tall} px");
                    Some((top, tall, bounds.w as f32 / UNIT as f32 * wide))
                }
                _ => None,
            })
        };
        let (top, tall, across) = panel(theme.lead(0)).expect("the bar");
        assert!((32.0..=36.0).contains(&tall), "{tall} px tall");
        assert!((5.0..=6.5).contains(&across), "{across} px wide");
        assert!((top + tall / 2.0 - row * 1.5).abs() <= 1.0, "in its middle");
        // Its name stands on the line of the count and the time beside it.
        let lines: Vec<i32> = (grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Text { text, y, .. } if ["claude-1", "2", "<1m"].contains(&&**text) => {
                    Some(*y)
                }
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 3, "the name, the count and the time");
        assert!(lines.iter().all(|y| *y == lines[0]), "one line: {lines:?}");
        let (lit_top, lit_tall, _) = panel(theme.row_hover).expect("the row's fill");
        let (top, tall, _) = panel(theme.approval).expect("the pill");
        assert!(top - lit_top >= 5.0, "{top} under {lit_top}");
        assert!(lit_top + lit_tall - (top + tall) >= 5.0);
    }

    #[test]
    fn agents_layout_lists_projects_and_moves_the_foot() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.app_mut().open(&first.join("notes.txt")).unwrap();
        spaces.handle(Event::Resize(184, 44));
        spaces.open(second);
        spaces.app_mut().tab_for("Codex", "s2");
        let Request::Agent(mut working) = event(AgentState::Working, "Working") else {
            unreachable!()
        };
        working.session = "s2".into();
        working.agent = "Codex".into();
        spaces.app_mut().serve(Request::Agent(working));
        spaces.app_mut().tab_for("Claude Code", "s1");
        spaces
            .app_mut()
            .serve(event(AgentState::NeedsYou, "Allow?"));
        spaces.app_mut().run(Command::Layout(2));
        let text = screen(&spaces).text();
        for word in [
            "WORKSPACES",
            "api-server",
            "infra",
            "AGENTS",
            crate::above::approval_word(),
            "notes.txt",
            "Files",
            "Changes",
        ] {
            assert!(text.contains(word), "{text}")
        }
        assert!(
            text.find(crate::above::approval_word()).unwrap() < text.find("working").unwrap(),
            "{text}"
        );
        assert!(!bar(&spaces).contains("api-server"));
        assert!(screen(&spaces).row_text(1).contains("✓"));
        assert!(!text.contains("hidden while"));
        let row = screen(&spaces).row_text(0);
        let files = row.split_once("Files").unwrap().0.chars().count() as u16;
        click(&mut spaces, MouseKind::Left, (files, 0));
        assert!(!spaces.app().agents_layout());
    }
    #[test]
    fn agents_layout_aligns_marks_and_follows_focus_across_sessions() {
        use cellix_render::{Paint, UNIT};
        let (_dir, first, _) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.handle(Event::Resize(150, 40));
        spaces.app_mut().tab_for("Claude Code", "s1");
        spaces
            .app_mut()
            .serve(event(AgentState::NeedsYou, "Allow?"));
        spaces.app_mut().tab_for("Codex", "s2");
        let Request::Agent(mut working) = event(AgentState::Working, "Working") else {
            unreachable!()
        };
        working.agent = "Codex".into();
        working.session = "s2".into();
        spaces.app_mut().serve(Request::Agent(working));
        spaces.app_mut().run(Command::Layout(2));
        let grid = screen(&spaces);
        assert!(
            grid.paint_on_row(1)
                .any(|p| matches!(p, Paint::Monogram { letter: 'A', .. }))
        );
        assert!(grid.paint_on_row(0).any(|p| matches!(
            p,
            Paint::Icon {
                icon: Icon::Git,
                ..
            }
        )));
        let rows = spaces.visible_layout_rows();
        for (id, icon, state) in [
            ("s1", Icon::AgentClaude, crate::above::approval_word()),
            ("s2", Icon::AgentCodex, "working"),
        ] {
            let y = rows
                .iter()
                .position(|row| matches!(row, LayoutRow::Agent(_,a,_) if a.session==id))
                .unwrap() as u16;
            let grid = screen(&spaces);
            assert!(grid.row_text(y).contains(state));
            assert!(grid.paint_on_row(y).any(
                |p| matches!(p,Paint::Icon{icon:shown,bounds,..} if *shown==icon && bounds.x<5*UNIT)
            ));
            // One that needs the person has the pill its notification has, its time before it.
            let time = (grid.paint_on_row(y)).find_map(|p| match p {
                Paint::Text {
                    align_right: true,
                    x,
                    ..
                } => Some(*x),
                _ => None,
            });
            let time = time.expect("its time");
            let amber = spaces.theme().approval;
            let mark = (grid.paint_on_row(y)).find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if *fill == amber => Some(*bounds),
                Paint::Spinner { bounds, .. } => Some(*bounds),
                _ => None,
            });
            if id == "s1" {
                // On cells the pill is its words: the time a column before them.
                assert!(mark.is_none(), "no dot beside the pill");
                let row: String = grid.row_text(y).chars().take(38).collect();
                assert!(row.contains(&format!("<1m ◉ {state}")), "{row:?}");
            } else {
                assert_eq!((time, mark.expect("its state").x), (33 * UNIT, 34 * UNIT));
            }
            click(&mut spaces, MouseKind::Left, (34, y));
            assert!(spaces.app().layout_session_active(id));
            assert!(screen(&spaces).paint_on_row(y).any(|p|matches!(p,Paint::Panel{fill:Some(color),bounds,..} if *color==spaces.theme().row_active && bounds.x==UNIT)));
        }
    }

    /// The "+" alone in New Workspace's chip is raised a twelfth of its line onto the chip's
    /// middle, about 3 px at Desktop's size: it stood 16 px under the chip's top and 10 over
    /// its foot. Beside its words it stays level with their small letters (#190).
    #[test]
    fn a_plus_alone_stands_in_its_chips_middle() {
        use cellix_render::{FontMeasure, Paint, UNIT, units};
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        let tall: Rc<dyn Measure> = Rc::new(FontMeasure::new(17, 54).with_type_row(36));
        let lift = crate::measures::lone_plus_lift(tall.as_ref());
        assert!(
            (lift * 54.0 - 3.0).abs() < 0.5,
            "about 3 px: {}",
            lift * 54.0
        );
        // The plus against a workspace's name on the same row, in units.
        let plus_under_name = |spaces: &mut Workspaces, width: u16| {
            spaces.handle(Event::Resize(width, 30));
            for workspace in &mut spaces.list {
                workspace.space.set_measure(tall.clone());
            }
            spaces.handle(Event::Tick);
            let grid = screen(spaces);
            let y_of = |words: &str| {
                (grid.paint.iter())
                    .find_map(|p| match p {
                        Paint::Text { text, y, .. } if text == words && *y > 27 * UNIT => Some(*y),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{words} at {width}: {}", grid.text()))
            };
            let alone = !grid.row_text(29).contains("New Workspace");
            (y_of("+") - y_of("infra"), alone)
        };
        let (beside, alone) = plus_under_name(&mut spaces, 100);
        assert!(!alone, "with its words at 100 columns");
        let (by_itself, alone) = plus_under_name(&mut spaces, 170);
        assert!(alone, "alone at 170 columns");
        assert_eq!(by_itself, beside - units(lift), "raised by the lift alone");
    }

    #[test]
    fn the_bar_shows_every_workspace_and_a_click_switches() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        // Even with one, the bar is there, with a button that says what it does.
        assert!(spaces.shows_bar());
        assert_eq!(
            spaces.app().size(),
            (100, 29),
            "in a window this narrow the bar takes a row"
        );
        let row = bar(&spaces);
        assert!(
            row.contains("api-server") && row.contains("+ New Workspace"),
            "{row}"
        );

        spaces.open(second.clone());
        assert!(spaces.shows_bar());
        for workspace in &spaces.list {
            assert_eq!(
                workspace.space.size(),
                (100, 29),
                "the bar takes a row from each"
            );
        }
        let row = bar(&spaces);
        assert!(row.contains("api-server") && row.contains("infra"), "{row}");
        assert!(row.contains("dev-box"), "the machine is named: {row}");
        assert!(row.contains("+ New Workspace"), "its button says so: {row}");
        assert!(!row.contains("Ctrl+P"), "{row}");
        // The status bar is above it.
        assert!(screen(&spaces).row_text(28).contains("Ctrl+P"));
        // A wider window has room for both in one row: the workspaces lead the status bar's,
        // their button its mark alone. Narrowed again, the bar has its own row back.
        spaces.handle(Event::Resize(170, 30));
        assert_eq!(spaces.app().size(), (170, 30));
        let row = bar(&spaces);
        assert!(
            !row.contains("New Workspace") && row.contains(" + "),
            "{row}"
        );
        let (names, machine) = (row.find("infra").unwrap(), row.find("dev-box").unwrap());
        let hint = row.find("Ctrl+P").expect("the status bar's words");
        assert!(names < hint && hint < machine, "in that order: {row}");
        spaces.handle(Event::Resize(100, 30));
        assert_eq!(spaces.app().size(), (100, 29));

        assert_eq!(spaces.active, 0);
        let grid = screen(&spaces);
        click(&mut spaces, MouseKind::Left, spot(&grid, 29, "infra"));
        assert_eq!(spaces.active, 1);
        assert!(spaces.take_switched(), "the whole screen is sent again");
        assert_eq!(spaces.app().workspace.root(), second);

        // Ghostty draws the last row down into its bottom padding, so the lower half of a
        // tile is past the grid's last row. A click there still lands on the tile.
        let (x, _) = spot(&grid, 29, "api-server");
        click(&mut spaces, MouseKind::Left, (x, 30));
        assert_eq!(spaces.active, 0, "a click under the last row is on the bar");
        let (x, _) = spot(&grid, 29, "infra");
        click(&mut spaces, MouseKind::Left, (x, 31));
        assert_eq!(spaces.active, 1);
    }

    /// Some machines have long names, as CI's Macs do: the name gives way rather than
    /// covering New Workspace, which a click needs to find.
    #[test]
    fn a_long_machine_name_leaves_the_bar_its_buttons() {
        let (_dir, first, second) = projects();
        let start: Starter = Box::new(|root, size| Workspace {
            space: App::new(root, size).into(),
            server: None,
        });
        let long = "Mac-1762900000-iad20-gt1021-0ace7a96-99fb-47be-b5dc-271f74ee0e80".to_string();
        let mut spaces = Workspaces::new((100, 30), long.clone(), start);
        spaces.open(first);
        spaces.open(second);
        let row = bar(&spaces);
        assert!(row.contains("+ New Workspace"), "{row}");
        assert!(!row.contains("iad20"), "the name gives way: {row}");
        // A short one, with room, still shows.
        assert!(spaces_named("dev-box").contains("dev-box"));
    }

    /// The window the TeX tests have on CI: 140 columns, one workspace, a machine with a
    /// long name. What BibTeX said ends with the file it couldn't open, and the bar the
    /// workspaces share cut that off to keep the cursor's place.
    #[test]
    fn a_long_message_in_the_shared_bar_keeps_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("paper");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "As Knuth shows.\n").unwrap();
        let start: Starter = Box::new(|root, size| Workspace {
            space: App::new(root, size).into(),
            server: None,
        });
        let mut spaces = Workspaces::new((160, 30), "ip-10-0-129-183".to_string(), start);
        spaces.open(root.clone());
        spaces.app_mut().open(&root.join("notes.txt")).unwrap();
        // Five letters longer than BibTeX's, for the count of problems the bar had there.
        let said =
            "Built in 0.3 s, but BibTeX failed: I couldn't open database file missing-refs.bib";
        spaces.app().say(said);
        let row = bar(&spaces);
        assert!(row.contains("paper"), "{row}");
        assert!(row.contains("missing-refs.bib"), "{row}");
        assert!(row.contains("ip-10-0-129-183"), "{row}");
    }

    /// On a row with room a workspace's chip is tall enough for its words to stand in its
    /// middle, and nothing in the bar is raised: raised, as it is on the terminal's line for
    /// air at the window's edge, the words stood high in their chips.
    #[test]
    fn on_a_tall_row_nothing_in_the_bar_is_raised() {
        use cellix_render::{FontMeasure, Icon, Paint, UNIT, units};
        let (_dir, first, _) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.handle(Event::Resize(170, 30));
        spaces.app_mut().set_branch("main");
        let row = i32::from(spaces.size().1 - 1) * UNIT;
        // Anything of the bar's starts after this, raised or not.
        let foot = row - UNIT / 2;
        // The chip in front, the branch's mark and a word of the bar's, from the row's top.
        let places = |spaces: &Workspaces| {
            let grid = screen(spaces);
            let accent = spaces.theme().accent;
            let chip = grid.paint.iter().find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if *fill == accent && bounds.y > foot => Some(bounds.y - row),
                _ => None,
            });
            let mark = grid.paint.iter().find_map(|p| match p {
                Paint::Icon {
                    bounds,
                    icon: Icon::Git,
                    ..
                } if bounds.y > foot => Some(bounds.y - row),
                _ => None,
            });
            let word = grid.paint.iter().find_map(|p| match p {
                Paint::Text { text, y, .. } if text == "main" && *y > foot => Some(*y - row),
                _ => None,
            });
            (
                chip.expect("a chip"),
                mark.expect("a mark"),
                word.expect("a word"),
            )
        };
        let tall = Rc::new(FontMeasure::new(17, 50).with_type_row(36));
        spaces.app_mut().set_measure(tall);
        let (chip, mark, word) = places(&spaces);
        // On a row with room the chips are the status bar's items' height (#159), the one-row
        // foot's where the bar shares the status bar's row.
        assert_eq!((chip, word), (units(spaces.chip_inset()), 0));
        assert!(mark >= 0, "{mark}");
        // On the terminal's own line the bar is raised, its words a little more. The
        // branch's mark, a whole row tall, goes no further than the bar: further, a sliver of
        // it was drawn in the row above.
        let line = Rc::new(FontMeasure::new(17, 36));
        spaces.app_mut().set_measure(line);
        let (chip, mark, word) = places(&spaces);
        assert_eq!(chip, units(CHIP_INSET) - units(BAR_LIFT));
        assert!(
            mark >= -units(BAR_LIFT),
            "raised with the bar and no further: {mark}"
        );
        assert_eq!(word, -units(BAR_LIFT) - units(WORD_LIFT));
    }

    fn spaces_named(machine: &str) -> String {
        let (_dir, first, _) = projects();
        let start: Starter = Box::new(|root, size| Workspace {
            space: App::new(root, size).into(),
            server: None,
        });
        let mut spaces = Workspaces::new((100, 30), machine.to_string(), start);
        spaces.open(first);
        bar(&spaces)
    }

    /// Behind a layer, another workspace's name and what it's doing still stand 4.5 to 1 off
    /// the foot, "needs you" most of all, in both themes: halfway to the ground they were 2
    /// to 1 in the light one (#197).
    #[test]
    fn a_workspace_behind_a_layer_is_still_read() {
        use cellix_render::Paint;
        for light in [true, false] {
            let (_dir, first, second) = projects();
            let mut spaces = spaces();
            spaces.open(first);
            spaces.open(second);
            spaces.list[1].space.tab_for("Claude Code", "s1");
            spaces.list[1]
                .space
                .serve(event(AgentState::NeedsYou, "Allow sqlx migrate run?"));
            let measure: Rc<dyn Measure> =
                Rc::new(cellix_render::FontMeasure::new(17, 54).with_type_row(36));
            for workspace in &mut spaces.list {
                workspace.space.set_measure(measure.clone());
                workspace.space.follow_terminal_theme(Some(light));
            }
            spaces.handle(Event::Resize(150, 30));
            spaces.show_tab(Tab::Workspaces);
            assert!(spaces.layer.is_some(), "the layer is up");
            let theme = *spaces.theme();
            let ground = theme.workspaces.bg;
            let grid = screen(&spaces);
            let foot = grid.height() - 1;
            let colour = |words: &str| {
                (grid.paint_on_row(foot))
                    .find_map(|p| match p {
                        Paint::Text { text, color, .. } if text == words => Some(*color),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{words} in the foot: {}", grid.text()))
            };
            for words in ["infra", "needs you"] {
                let ratio = crate::theme::contrast(colour(words), ground);
                assert!(ratio >= 4.5, "light {light}: {words} at {ratio:.2} to 1");
            }
            assert_eq!(
                colour("needs you"),
                crate::theme::readable(theme.attention, ground, 4.5),
                "light {light}: in the attention colour"
            );
        }
    }

    #[test]
    fn a_tile_says_what_its_agent_is_doing() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        // The workspace behind still hears from its agents, and its tile says so.
        spaces.list[1].space.tab_for("Claude Code", "s1");
        spaces.list[1]
            .space
            .serve(event(AgentState::Working, "Working"));
        assert!(bar(&spaces).contains("infra working"), "{}", bar(&spaces));
        spaces.list[1]
            .space
            .serve(event(AgentState::NeedsYou, "Allow sqlx migrate run?"));
        assert!(bar(&spaces).contains("infra needs you"), "{}", bar(&spaces));
        spaces.list[1]
            .space
            .serve(event(AgentState::Idle, "Finished"));
        assert!(
            bar(&spaces).contains("infra done just now"),
            "{}",
            bar(&spaces)
        );
        spaces.list[1]
            .space
            .serve(event(AgentState::Working, "Working"));
        assert!(bar(&spaces).contains("infra working"), "{}", bar(&spaces));
    }

    /// A tile shows what its agents are doing with the marks their tabs have: the spinner
    /// while one works, the needs-you colour's dot while one asks. On the tile in front, the
    /// accent, the spinner is in the chip's ink and the dot keeps its colour, ringed in the ink.
    #[test]
    fn a_tiles_marks_are_its_tabs() {
        use cellix_render::{FontMeasure, Paint, UNIT};
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.handle(Event::Resize(140, 30));
        spaces
            .app_mut()
            .set_measure(Rc::new(FontMeasure::new(17, 36)));
        let foot = i32::from(spaces.size().1 - 1) * UNIT - UNIT / 2;
        // The marks on the bar, as (colour, turning, left edge, size) in the order drawn.
        let marks = |spaces: &Workspaces| -> Vec<(Rgb, bool, i32, i32)> {
            let grid = screen(spaces);
            let found = grid.paint.iter().filter_map(|p| match p {
                Paint::Spinner {
                    bounds,
                    color,
                    step,
                } if bounds.y > foot => Some((*color, step.is_some(), bounds.x, bounds.h)),
                _ => None,
            });
            found.collect()
        };
        let theme = *spaces.theme();
        let (front, behind) = (spaces.active, 1 - spaces.active);
        for index in [front, behind] {
            spaces.list[index].space.tab_for("Claude Code", "s1");
        }
        // Behind, working: the accent's spinner; asking: the needs-you dot.
        spaces.list[behind]
            .space
            .serve(event(AgentState::Working, "Working"));
        let shown = marks(&spaces);
        assert!(
            shown.iter().any(|m| m.0 == theme.accent && m.1),
            "{shown:?}"
        );
        spaces.list[behind]
            .space
            .serve(event(AgentState::NeedsYou, "Allow sqlx migrate run?"));
        let shown = marks(&spaces);
        assert!(
            shown.iter().any(|m| m.0 == theme.attention && !m.1),
            "{shown:?}"
        );
        // In front, on the accent: the spinner in the ink, the dot ringed in it.
        spaces.list[front]
            .space
            .serve(event(AgentState::Working, "Working"));
        let ink = theme.button_text;
        assert!(
            marks(&spaces).iter().any(|m| m.0 == ink && m.1),
            "{:?}",
            marks(&spaces)
        );
        spaces.list[front]
            .space
            .serve(event(AgentState::NeedsYou, "Allow cargo publish?"));
        // Its dot keeps its colour in a ring of the ink about 2 px wide: plain, it stood on the
        // accent at 1.23:1 (0.11.0's release review). Both tiles' dots are one size.
        let shown = marks(&spaces);
        let dots: Vec<_> = shown
            .iter()
            .filter(|m| m.0 == theme.attention && !m.1)
            .collect();
        // Both tiles ask, and the status bar's words say so after the same dot.
        assert!(dots.len() >= 2, "both tiles ask: {shown:?}");
        assert!(dots.iter().all(|d| d.3 == dots[0].3), "one size: {shown:?}");
        let ringed = |colour: Rgb, shown: &[(Rgb, bool, i32, i32)]| {
            // The ring's middle is the dot's, and it stands about 2 px out from it: a dot's
            // ink is half its square, which is as tall as its bounds, at 36 px a row.
            let middle = |m: &(Rgb, bool, i32, i32)| m.2 * 2 + m.3 * 36 / 17;
            let rings = shown.iter().filter(|r| r.0 == ink && !r.1);
            let pair = rings.into_iter().find_map(|ring| {
                let dot = shown.iter().find(|m| {
                    m.0 == colour && !m.1 && m.3 < ring.3 && (middle(ring) - middle(m)).abs() <= 2
                });
                dot.map(|dot| (ring, dot))
            });
            let (ring, dot) =
                pair.unwrap_or_else(|| panic!("{colour:?} ringed in the ink: {shown:?}"));
            let px = |h: i32| h as f32 / UNIT as f32 * 36.0 / 2.0;
            let width = (px(ring.3) - px(dot.3)) / 2.0;
            assert!((1.5..=2.5).contains(&width), "a ring {width} px wide");
        };
        ringed(theme.attention, &shown);
        // So is every other dot on the chip in front: a finished turn's keeps its green.
        spaces.list[front]
            .space
            .serve(event(AgentState::Working, "Working"));
        spaces.list[front]
            .space
            .serve(event(AgentState::Idle, "Finished"));
        let shown = marks(&spaces);
        ringed(theme.git_added, &shown);
    }

    #[test]
    fn what_needs_you_anywhere_reaches_the_terminal_only_while_cellix_is_behind() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        // In front, the person sees it: the inbox has it, the terminal isn't told.
        spaces.list[1].space.tab_for("Claude Code", "s1");
        spaces.list[1]
            .space
            .serve(event(AgentState::NeedsYou, "Allow sqlx migrate run?"));
        spaces.poll();
        assert!(spaces.notifications.is_empty());
        assert!(spaces.list[1].space.inbox.has("ask:s1"));

        // Behind another window, news from a workspace in the back is told, once.
        spaces.set_focused(false);
        spaces.list[1]
            .space
            .serve(event(AgentState::Working, "Working"));
        assert!(!spaces.list[1].space.inbox.has("ask:s1"), "answered");
        spaces.list[1]
            .space
            .serve(event(AgentState::NeedsYou, "Allow cargo publish?"));
        spaces.poll();
        assert_eq!(
            std::mem::take(&mut spaces.notifications),
            vec![(
                "Cellix · infra".to_string(),
                "Allow cargo publish?".to_string()
            )]
        );
        spaces.poll();
        assert!(spaces.notifications.is_empty(), "one per event");

        // More within the gap waits, and goes as one when it's over.
        spaces.list[1]
            .space
            .serve(event(AgentState::Idle, "Finished"));
        spaces.list[0]
            .space
            .serve(Request::Test(cellix_agent::TestRun {
                command: "cargo test".to_string(),
                passed: false,
                output: "test refunds ... FAILED".to_string(),
            }));
        spaces.poll();
        assert!(spaces.notifications.is_empty(), "rate-limited");
        let inbox = &spaces.list[1].space.inbox.items;
        assert_eq!(inbox.len(), 1, "finished replaces asking: {inbox:?}");
        assert_eq!(inbox[0].title, "Claude Code finished its turn");
        assert_eq!(
            spaces.list[0].space.inbox.items[0].title,
            "cargo test failed"
        );

        // Coming back, what wasn't told yet isn't told at all.
        spaces.set_focused(true);
        spaces.set_focused(false);
        spaces.list[1]
            .space
            .serve(event(AgentState::Working, "Working"));
        spaces.poll();
        assert!(spaces.notifications.is_empty());

        // Turned off in Settings, nothing goes.
        spaces.list[0].space.settings.notify = Some(false);
        spaces.list[1]
            .space
            .serve(event(AgentState::NeedsYou, "Allow rm -rf target?"));
        spaces.notifier = Notifier::default();
        spaces.poll();
        assert!(spaces.notifications.is_empty());
        assert!(
            spaces.list[1].space.inbox.has("ask:s1"),
            "the inbox still has it"
        );
    }

    /// The row on screen holding `text`, and the column it starts at.
    #[test]
    fn closing_a_tile_asks_as_quitting_does_and_the_rest_carry_on() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.open(second.clone());
        spaces.list[1]
            .space
            .open(&second.join("notes.txt"))
            .unwrap();
        spaces.switch(1);
        type_text(&mut spaces, "draft ");
        spaces.switch(0);

        // Middle-click on its tile, as on a tab: it comes to the front and asks.
        let grid = screen(&spaces);
        click(&mut spaces, MouseKind::Middle, spot(&grid, 29, "infra"));
        assert_eq!(spaces.active, 1);
        let text = screen(&spaces).text();
        assert!(text.contains("Save changes to notes.txt?"), "{text}");
        let grid = screen(&spaces);
        let at = spot(
            &grid,
            (0..30)
                .find(|&y| grid.row_text(y).contains("Don't Save"))
                .unwrap(),
            "Don't Save",
        );
        click(&mut spaces, MouseKind::Left, at);

        assert_eq!(spaces.list.len(), 1);
        assert!(!spaces.quit, "Cellix goes on with the other");
        assert_eq!(spaces.app().workspace.root(), first);
        assert!(!bar(&spaces).contains("infra"), "{}", bar(&spaces));
        assert_eq!(spaces.app().size(), (100, 29));
        let _ = fs::remove_dir_all(crate::hold::folder_of(&second));
    }

    #[test]
    fn quitting_asks_each_workspace_in_turn_and_cancel_stops_it() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.open(second.clone());
        for (index, root) in [(0, &first), (1, &second)] {
            spaces.switch(index);
            spaces.app_mut().open(&root.join("notes.txt")).unwrap();
            type_text(&mut spaces, "draft ");
        }
        spaces.switch(0);
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let answer = |spaces: &mut Workspaces, button: &str| {
            let grid = screen(spaces);
            let y = (0..30)
                .find(|&y| grid.row_text(y).contains(button))
                .unwrap();
            click(spaces, MouseKind::Left, spot(&grid, y, button));
        };

        key(&mut spaces, Key::Char('q'), ctrl);
        answer(&mut spaces, "Don't Save");
        // The first is gone, and the second asks about its own file.
        assert_eq!(spaces.list.len(), 1);
        assert!(
            screen(&spaces)
                .text()
                .contains("Save changes to notes.txt?")
        );
        answer(&mut spaces, "Cancel");
        assert!(!spaces.quit, "Cancel keeps Cellix open");
        assert_eq!(spaces.list.len(), 1);
        // Nothing asks again unbidden.
        spaces.poll();
        assert!(!spaces.app().asking());

        key(&mut spaces, Key::Char('q'), ctrl);
        answer(&mut spaces, "Don't Save");
        assert!(spaces.quit);
        for root in [&first, &second] {
            let _ = fs::remove_dir_all(crate::hold::folder_of(root));
        }
    }

    /// What comes in the same read as the quit, after it, goes nowhere: the release of the
    /// click on Stop and Quit, a key, the tick, a resize. It went to the app in front, which
    /// had gone with the last workspace, and Cellix panicked as it quit.
    #[test]
    fn what_comes_after_the_last_workspace_quits_goes_nowhere() {
        let (_dir, first, _) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        key(&mut spaces, Key::Char('q'), ctrl);
        assert!(
            spaces.quit && spaces.list.is_empty(),
            "nothing to ask: it quits"
        );
        click(&mut spaces, MouseKind::Up, (10, 10));
        key(&mut spaces, Key::Char('x'), Mods::default());
        spaces.handle(Event::Tick);
        spaces.handle(Event::Resize(80, 24));
        spaces.poll();
        assert!(spaces.quit && spaces.list.is_empty());
        let _ = fs::remove_dir_all(crate::hold::folder_of(&first));
    }

    #[test]
    fn a_folder_opens_beside_this_one_and_keys_move_between_them() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        // A home of its own, so what the finder suggests is only what's here.
        spaces.app_mut().home = Some(_dir.path().to_path_buf());
        // The bar's button asks for the folder.
        let grid = screen(&spaces);
        click(
            &mut spaces,
            MouseKind::Left,
            spot(&grid, 29, "New Workspace"),
        );
        let text = screen(&spaces).text();
        assert!(text.contains("Folder or path to open"), "{text}");
        assert!(
            text.contains("infra") && text.contains("beside this one"),
            "{text}"
        );
        type_text(&mut spaces, "infra");
        key(&mut spaces, Key::Enter, Mods::default());
        assert_eq!(spaces.list.len(), 2);
        assert_eq!(spaces.active, 1, "the new one comes to the front");
        assert_eq!(
            spaces.app().workspace.root(),
            dunce::canonicalize(&second).unwrap()
        );

        let both = Mods {
            ctrl: true,
            alt: true,
            ..Mods::default()
        };
        key(&mut spaces, Key::PageDown, both);
        assert_eq!(spaces.active, 0, "round to the first");
        key(&mut spaces, Key::PageUp, both);
        assert_eq!(spaces.active, 1);

        // A name that's no folder says so. The palette asks too.
        spaces.app_mut().home = Some(_dir.path().to_path_buf());
        spaces.app_mut().run(Command::OpenWorkspace);
        type_text(&mut spaces, "nowhere");
        key(&mut spaces, Key::Enter, Mods::default());
        assert_eq!(spaces.list.len(), 2);
        assert!(
            screen(&spaces)
                .text()
                .contains("There's no folder at nowhere")
        );
    }

    /// A typed path that names no folder offers to create it and open it, with a git
    /// repository or without, and says plainly why when it can't be: a file in the way, a
    /// name no folder can have, too many folders missing, or a folder that can't be written in.
    #[test]
    fn the_folder_finder_creates_a_folder_a_typed_path_names() {
        let (dir, first, _second) = projects();
        let home = dunce::canonicalize(dir.path()).unwrap();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.app_mut().home = Some(home.clone());
        spaces.app_mut().run(Command::OpenWorkspace);
        let text = screen(&spaces).text();
        assert!(text.contains("Folder or path to open or create"), "{text}");

        // Nothing there: the offer is picked, and Enter makes it, the folder over it too.
        type_text(&mut spaces, "~/fresh/app");
        let text = screen(&spaces).text();
        assert!(
            text.contains("Create folder ~/fresh/app and open it"),
            "{text}"
        );
        assert!(text.contains("Enter creates and opens it"), "{text}");
        key(&mut spaces, Key::Enter, Mods::default());
        let made = home.join("fresh/app");
        assert!(made.is_dir());
        assert!(!made.join(".git").exists(), "no repository unless asked");
        assert_eq!(spaces.list.len(), 2);
        assert_eq!(spaces.app().workspace.root(), made);

        // The choices under it say what they do, and the path says where it will be made. Git
        // ticked starts a repository there too, and the folder is made only on the offer.
        spaces.app_mut().home = Some(home.clone());
        spaces.app_mut().run(Command::OpenWorkspace);
        type_text(&mut spaces, "~/withrepo");
        let text = screen(&spaces).text();
        let whole = home.join("withrepo");
        // The whole path where it fits; where it doesn't (a long temporary folder, as CI's
        // macOS has), the folders nearest the start give way to "…", and "Makes" stays.
        let makes = text
            .lines()
            .find(|line| line.contains("Makes "))
            .unwrap_or_else(|| panic!("no Makes line: {text}"));
        assert!(
            makes.trim_end().ends_with("/withrepo")
                && (makes.contains(&whole.display().to_string()) || makes.contains("…/")),
            "{text}"
        );
        assert!(text.contains("☐ Start a git repository"), "{text}");
        assert!(text.contains("to track changes"), "{text}");
        assert!(text.contains("☐ Set up a project harness"), "{text}");
        key(&mut spaces, Key::Down, Mods::default());
        key(&mut spaces, Key::Enter, Mods::default());
        let text = screen(&spaces).text();
        assert!(text.contains("☑ Start a git repository"), "{text}");
        assert!(text.contains("☐ Set up a project harness"), "{text}");
        assert!(!home.join("withrepo").exists(), "ticking makes nothing");
        // The ticks stay as the name changes.
        type_text(&mut spaces, "x");
        assert!(screen(&spaces).text().contains("☑ Start a git repository"));
        key(&mut spaces, Key::Backspace, Mods::default());
        key(&mut spaces, Key::Enter, Mods::default());
        assert!(home.join("withrepo/.git").is_dir(), "a repository");
        assert_eq!(spaces.list.len(), 3);
        assert_eq!(spaces.app().workspace.root(), home.join("withrepo"));

        // What can't be made says why, and Enter on it opens nothing and leaves the finder.
        fs::write(home.join("notes.txt"), "a file\n").unwrap();
        fs::create_dir(home.join("locked")).unwrap();
        let cant = [
            ("~/notes.txt", "Can't create ~/notes.txt: a file is there"),
            (
                "~/notes.txt/inside",
                "~/notes.txt/inside: ~/notes.txt is a file",
            ),
            ("~/odd:name", "can't hold \u{201c}:\u{201d}"),
            ("~/a/b/c/d", "4 folders are missing"),
        ];
        for (typed, said) in cant {
            spaces.app_mut().home = Some(home.clone());
            spaces.app_mut().run(Command::OpenWorkspace);
            type_text(&mut spaces, typed);
            let text = screen(&spaces).text();
            assert!(text.contains(said), "{typed}: {text}");
            assert!(!text.contains("Create folder"), "{typed}: {text}");
            key(&mut spaces, Key::Enter, Mods::default());
            assert_eq!(spaces.list.len(), 3, "{typed} opened nothing");
            assert!(
                screen(&spaces).text().contains(said),
                "{typed}: the finder stays"
            );
            key(&mut spaces, Key::Esc, Mods::default());
        }
        assert!(!home.join("a").exists(), "nothing made");
        // A folder this user can't write in. Root can write anywhere, so it isn't tried there.
        #[cfg(unix)]
        if unsafe { libc::geteuid() } != 0 {
            use std::os::unix::fs::PermissionsExt;
            let locked = home.join("locked");
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
            spaces.app_mut().home = Some(home.clone());
            spaces.app_mut().run(Command::OpenWorkspace);
            type_text(&mut spaces, "~/locked/new");
            let text = screen(&spaces).text();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(text.contains("you can't write in ~/locked"), "{text}");
            key(&mut spaces, Key::Esc, Mods::default());
        }
    }

    #[test]
    fn the_folder_finder_walks_down_a_path_with_tab() {
        let (dir, first, _second) = projects();
        fs::create_dir_all(dir.path().join("work/deep/inside")).unwrap();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.app_mut().home = Some(dir.path().to_path_buf());
        spaces.app_mut().run(Command::OpenWorkspace);
        // A path lists the folders in it as it's typed.
        type_text(&mut spaces, "~/wo");
        let text = screen(&spaces).text();
        assert!(text.contains("~/work"), "{text}");
        // Tab goes into the picked one, and lists what's inside.
        key(&mut spaces, Key::Tab, Mods::default());
        let text = screen(&spaces).text();
        assert!(text.contains("~/work/deep"), "{text}");
        assert!(text.contains("this folder"), "{text}");
        key(&mut spaces, Key::Down, Mods::default());
        key(&mut spaces, Key::Tab, Mods::default());
        assert!(screen(&spaces).text().contains("~/work/deep/inside"));
        // Enter on the folder itself opens it.
        key(&mut spaces, Key::Enter, Mods::default());
        assert_eq!(spaces.list.len(), 2);
        let opened = dunce::canonicalize(dir.path().join("work/deep")).unwrap();
        assert_eq!(spaces.app().workspace.root(), opened);
    }

    /// The empty field's hint says Tab goes into a folder, and the hint goes with the first
    /// letter typed: someone who typed a name saw the folder they meant in the list, and
    /// nothing saying how to carry on into it. The field's far end says what the keys do
    /// with the folder picked, for as long as something is typed.
    #[test]
    fn the_folder_finder_says_what_tab_and_enter_do_while_a_name_is_typed() {
        let (dir, first, _second) = projects();
        let long = "a".repeat(45);
        fs::create_dir_all(dir.path().join("workplace/app").join(&long)).unwrap();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.app_mut().home = Some(dir.path().to_path_buf());
        spaces.app_mut().run(Command::OpenWorkspace);
        let goes_in = cellix_components::palette::GOES_IN;
        // Nothing typed: the hint says it, and the field's end doesn't say it again.
        let text = screen(&spaces).text();
        assert!(text.contains("Tab goes into it"), "{text}");
        assert!(!text.contains(goes_in), "{text}");
        // A name finds the folder among the suggestions. The hint has gone, and the field
        // says what the keys do with the folder picked.
        type_text(&mut spaces, "work");
        let text = screen(&spaces).text();
        assert!(text.contains("~/workplace"), "{text}");
        assert!(text.contains(goes_in), "{text}");
        // Tab goes in. The folder itself is picked now, and Tab has nowhere to take it.
        key(&mut spaces, Key::Tab, Mods::default());
        let text = screen(&spaces).text();
        assert!(text.contains("~/workplace/app"), "{text}");
        assert!(text.contains("Enter opens it"), "{text}");
        assert!(!text.contains("Tab goes into it"), "{text}");
        // A folder inside it, picked, can be gone into in turn.
        key(&mut spaces, Key::Down, Mods::default());
        assert!(screen(&spaces).text().contains(goes_in));
        key(&mut spaces, Key::Tab, Mods::default());
        let text = screen(&spaces).text();
        assert!(text.contains("~/workplace/app/"), "{text}");
        assert!(text.contains("Enter opens it"), "{text}");
        // What's typed comes first: a path as long as the field, with its folder picked
        // under it, leaves no room to say anything.
        type_text(&mut spaces, &long[..40]);
        let text = screen(&spaces).text();
        assert!(text.contains(&long[..20]), "{text}");
        assert!(!text.contains("opens it"), "{text}");
    }

    #[cfg(unix)]
    fn leave_stopped_terminal(second: &Path) {
        let aside = crate::hold::folder_of(second).join("stopped");
        fs::create_dir_all(&aside).unwrap();
        let job = crate::hold::Job {
            name: "Terminal".to_string(),
            argv: vec!["sh".to_string()],
            env: Vec::new(),
            folder: second.to_path_buf(),
            size: (80, 24),
            pixels: (0, 0),
            member: None,
        };
        fs::write(aside.join("1-1.json"), serde_json::to_vec(&job).unwrap()).unwrap();
        fs::write(aside.join("1-1.log"), "$ cargo watch\r\n").unwrap();
    }

    /// At 100 columns the full label used to paint beneath Resume and
    /// clicking the left edge of Resume opened the folder picker.
    #[test]
    #[cfg(unix)]
    fn narrow_footer_keeps_new_and_resume_separate() {
        let (dir, first, second) = projects();
        leave_stopped_terminal(&second);
        let third = dir.path().join("integration-service");
        fs::create_dir(&third).unwrap();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second.clone());
        spaces.open(third);
        spaces.list[1].space.rejoin_sessions();
        spaces.poll();
        spaces.app_mut().home = Some(dir.path().to_path_buf());
        let grid = screen(&spaces);
        let row = grid.row_text(29);
        assert!(row.contains("Resume 1 Session"), "{row}");
        assert!(!row.contains("New Work"), "{row}");
        let plus = spot(&grid, 29, "+");
        click(&mut spaces, MouseKind::Left, plus);
        assert!(screen(&spaces).text().contains("Folder or path to open"));
        key(&mut spaces, Key::Esc, Mods::default());
        let (resume, _) = spaces.resume_button().unwrap();
        assert!(spaces.new_button().1 + BETWEEN <= resume);
        // Force even the small plus into the space the uncut names took.
        spaces.handle(Event::Resize(68, 30));
        let narrow = bar(&spaces);
        assert!(
            narrow.contains("Resume 1 Session") && narrow.contains('+'),
            "{narrow}"
        );
        assert!(
            spaces.new_button().1 + BETWEEN <= spaces.resume_button().unwrap().0,
            "{narrow}"
        );
        spaces.handle(Event::Resize(100, 30));
        click(&mut spaces, MouseKind::Left, (resume as u16, 29));
        assert_eq!(spaces.stopped(), 0);
        assert!(bar(&spaces).contains("New Workspace"));
        let _ = fs::remove_dir_all(crate::hold::folder_of(&second));
    }

    /// Unix only: sessions outlive Cellix only there.
    #[test]
    #[cfg(unix)]
    fn what_stopped_anywhere_resumes_from_the_bar() {
        let (_dir, first, second) = projects();
        leave_stopped_terminal(&second);
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second.clone());
        spaces.list[1].space.rejoin_sessions();
        spaces.poll();
        let row = bar(&spaces);
        assert!(row.contains("infra stopped"), "{row}");
        assert!(row.contains("Resume 1 Session"), "{row}");

        let grid = screen(&spaces);
        // Its tile has a mark as every other tile with something to say has: the dot, dimmed
        // as an ended tab's mark is. It had none (0.11.0's final review).
        let disabled = spaces.theme().disabled;
        let y = (0..grid.height()).find(|y| grid.row_text(*y).contains("infra stopped"));
        let y = y.expect("the bar");
        let dimmed = (0..grid.width()).any(|x| {
            let cell = grid.cell(x, y);
            cell.style.fg == disabled && cell.symbol == "●"
        });
        assert!(dimmed, "a dimmed dot: {row}");
        click(
            &mut spaces,
            MouseKind::Left,
            spot(&grid, 29, "Resume 1 Session"),
        );
        assert_eq!(spaces.list[1].space.stopped_count(), 0);
        // The button and the tile's word are gone. The status bar's own words are in the
        // row now, and may say what was resumed.
        let row = bar(&spaces);
        assert!(!row.contains("Resume 1 Session"), "{row}");
        assert!(!row.contains("infra stopped"), "{row}");
        let _ = fs::remove_dir_all(crate::hold::folder_of(&second));
    }

    /// The first screen had no way out at all: no button, and no key but those that pick.
    #[test]
    fn the_first_screen_can_be_quit_and_leaves_every_workspace_as_it_is() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first);
        spaces.open(second);
        spaces.choosing = true;
        spaces.fit();
        let grid = screen(&spaces);
        let row = (0..30)
            .find(|&y| grid.row_text(y).contains("Open"))
            .expect("the row under the list");
        let quit = spot(&grid, row, "Quit");
        let foot = spaces.size.1 - 1;
        assert!(
            grid.row_text(foot).trim_end().ends_with("Quit"),
            "and at the end of the foot, where every other screen has it"
        );
        assert!(!grid.row_text(0).contains('×'), "nothing in the corner");
        assert!(grid.text().contains("Ctrl+Q to quit"), "{}", grid.text());

        click(&mut spaces, MouseKind::Left, quit);
        assert!(spaces.quit, "the word quits");
        assert_eq!(spaces.list.len(), 2, "and closes nothing");
        assert!(spaces.choosing);

        spaces.quit = false;
        let button = spaces.quit_button().expect("a window this wide has it");
        let corner = (button.x + 1, button.y);
        assert_eq!(button.y, foot);
        click(&mut spaces, MouseKind::Move, corner);
        assert!(screen(&spaces).text().contains("stays as it is"));
        click(&mut spaces, MouseKind::Left, corner);
        assert!(spaces.quit, "the button at the foot quits");

        spaces.quit = false;
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        key(&mut spaces, Key::Char('q'), ctrl);
        assert!(
            spaces.quit,
            "and so does the key that quits everywhere else"
        );

        // Opening one still works from the row's other end.
        spaces.quit = false;
        click(&mut spaces, MouseKind::Left, spot(&grid, row, "Open"));
        assert!(!spaces.choosing && !spaces.quit);
    }

    #[test]
    fn started_away_from_a_project_what_is_running_comes_first() {
        let (_dir, first, second) = projects();
        let mut spaces = spaces();
        spaces.open(first.clone());
        spaces.open(second.clone());
        spaces.choosing = true;
        spaces.fit();
        assert!(!spaces.shows_bar());
        let grid = screen(&spaces);
        let text = grid.text();
        assert!(text.contains("2 workspaces are open on dev-box"), "{text}");
        assert!(text.contains("RUNNING ON DEV-BOX"), "{text}");
        let y = (0..30)
            .find(|&y| grid.row_text(y).contains("infra"))
            .unwrap();
        click(&mut spaces, MouseKind::Left, spot(&grid, y, "infra"));
        assert!(!spaces.choosing);
        assert_eq!(spaces.app().workspace.root(), second);
        assert!(spaces.shows_bar());
        assert_eq!(spaces.app().size(), (100, 29));

        // The keys pick one too.
        spaces.choosing = true;
        spaces.active = 0;
        key(&mut spaces, Key::Down, Mods::default());
        assert_eq!(spaces.active, 1);
        key(&mut spaces, Key::Down, Mods::default());
        assert_eq!(spaces.active, 0, "round to the first");
        key(&mut spaces, Key::Enter, Mods::default());
        assert!(!spaces.choosing);
        assert_eq!(spaces.app().workspace.root(), first);
    }

    /// A workspace that comes forward for the first time in this run, with its side pane open
    /// on an agent's tab, starts with the keyboard in that agent, so the cursor its prompt
    /// draws is where typing goes; one already used keeps the keyboard where it was left. An
    /// agent that asked to hear of focus is told it lost the keys as another workspace comes
    /// forward, and has them again as its own comes back.
    #[test]
    #[cfg(unix)]
    fn a_workspace_starts_with_the_keyboard_in_its_agent_and_keeps_it_where_it_was_left() {
        use std::time::Duration;
        let (_dir, first, second) = projects();
        let start: Starter = Box::new(|root, size| {
            let mut app = App::new(root.clone(), size);
            app.open(&root.join("notes.txt")).unwrap();
            // As a workspace comes back from the last run: its agent's tab in front of the
            // pane, and the keyboard in the file. Its agent writes down all it's sent.
            let log = root.join("heard.log");
            let script = format!(
                "stty raw -echo; printf '\\033[?1004hready'; cat > '{}'",
                log.display()
            );
            app.start_stand_in("Claude Code", &script);
            app.dock_for_test().focused = false;
            Workspace {
                space: app.into(),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((120, 30), "dev-box".to_string(), start);
        spaces.open(first.clone());
        // As Cellix starts, before its first frame.
        spaces.follow_keys();
        assert!(
            spaces.app_mut().dock_for_test().focused,
            "the keyboard starts in the agent"
        );
        let heard = |spaces: &mut Workspaces, root: &Path, told: &str| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                spaces.poll();
                let got = fs::read_to_string(root.join("heard.log")).unwrap_or_default();
                if got == told {
                    return;
                }
                assert!(
                    Instant::now() < deadline,
                    "sent {got:?} where {told:?} was wanted"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let ready = |spaces: &mut Workspaces| {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !spaces.app_mut().dock_for_test().sessions[0]
                .lines()
                .join("")
                .contains("ready")
            {
                assert!(Instant::now() < deadline, "the agent never started");
                spaces.poll();
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // It had the keys when it asked, as it takes it does: nothing to say.
        ready(&mut spaces);
        heard(&mut spaces, &first, "");

        // Another folder opens beside it and comes forward, with the keyboard in its agent;
        // the first's is told it hasn't the keys.
        let index = spaces.open(second.clone());
        spaces.switch(index);
        spaces.handle(Event::Tick);
        assert!(
            spaces.app_mut().dock_for_test().focused,
            "a new workspace starts in its agent too"
        );
        heard(&mut spaces, &first, "\x1b[O");
        ready(&mut spaces);
        heard(&mut spaces, &second, "");
        // The person presses its file: the keyboard is there, and its agent is told.
        let file = {
            let grid = screen(&spaces);
            let y = (0..30)
                .find(|&y| grid.row_text(y).contains("some notes"))
                .expect("its file in view");
            spot(&grid, y, "some notes")
        };
        click(&mut spaces, MouseKind::Left, file);
        click(&mut spaces, MouseKind::Up, file);
        assert!(!spaces.app_mut().dock_for_test().focused);
        heard(&mut spaces, &second, "\x1b[O");

        // Back to the first: it has the keyboard where it was left, in its agent.
        spaces.switch(0);
        spaces.handle(Event::Tick);
        assert!(spaces.app_mut().dock_for_test().focused);
        heard(&mut spaces, &first, "\x1b[O\x1b[I");
        // And the second, used already, is left where the person put the keyboard.
        spaces.switch(1);
        spaces.handle(Event::Tick);
        assert!(
            !spaces.app_mut().dock_for_test().focused,
            "kept in its file"
        );
        heard(&mut spaces, &first, "\x1b[O\x1b[I\x1b[O");
        heard(&mut spaces, &second, "\x1b[O");
    }

    /// A workspace held by a server in this process (`CELLIX_SERVER=inproc`) shows, through
    /// the protocol's encoder and decoder, what the same workspace shows held here: after
    /// each key, press and wheel notch the window's grid is the local one, field for field.
    /// A narrow window whose workspace bar has a row of its own, over a workspace drawn from
    /// the server's data (#115): the window's grid keeps its size and the bar its row
    /// (Codex's batch 1 review, 6).
    #[test]
    fn a_state_workspace_leaves_the_bar_its_own_row() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("api-server");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "first of the notes\n").unwrap();
        let held: Starter = Box::new(|root, size| {
            let mut app = App::new(root.clone(), size);
            app.open(&root.join("notes.txt")).unwrap();
            let core = crate::server::Core::new(app, None);
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            crate::client::OFFER_STATE.with(|offer| offer.set(true));
            let remote = crate::client::Remote::in_process(Rc::new(RefCell::new(core)), &display);
            crate::client::OFFER_STATE.with(|offer| offer.set(false));
            Workspace {
                space: Space::Remote(Box::new(remote.expect("the server takes its window"))),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((44, 20), "dev-box".to_string(), held);
        let screen = |spaces: &Workspaces| {
            let mut grid = Grid::new(44, 20, spaces.space().background());
            spaces.draw(&mut grid);
            grid
        };
        spaces.open(root);
        assert!(
            spaces.shows_bar() && !spaces.one_bar(),
            "the bar has its own row"
        );
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        loop {
            spaces.poll();
            if screen(&spaces).text().contains("first of the notes") {
                break;
            }
            assert!(Instant::now() < deadline, "{}", screen(&spaces).text());
        }
        let grid = screen(&spaces);
        assert_eq!((grid.width(), grid.height()), (44, 20));
        assert!(grid.row_text(19).contains("api-server"), "{}", grid.text());
    }

    /// Over a server the window has only the cell the bar's first item starts in, and its
    /// ink is at least the chip's air into it: the machine's name ends at least the bar's one
    /// gap before it, and less than a column more. At a column before the cell it stood 30 to
    /// 33 px from the item (the ui-expert's review of 0.39); its exact end comes with 1.40.
    #[test]
    fn a_terminal_counts_reviews_rows_only_where_the_person_sees_them() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("api-server");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "first\n").unwrap();
        for args in [
            &["init", "-q"][..],
            &["config", "user.email", "t@example.com"],
            &["config", "user.name", "Tester"],
            &["add", "."],
            &["commit", "-q", "-m", "base"],
        ] {
            let done = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .status();
            assert!(done.unwrap().success());
        }
        fs::write(root.join("notes.txt"), "second\n").unwrap();
        let held: Starter = Box::new(|root, size| {
            let core = crate::server::Core::new(App::new(root, size), None);
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            crate::client::OFFER_STATE.with(|offer| offer.set(true));
            let remote = crate::client::Remote::in_process(Rc::new(RefCell::new(core)), &display);
            crate::client::OFFER_STATE.with(|offer| offer.set(false));
            Workspace {
                space: Space::Remote(Box::new(remote.expect("the server takes its window"))),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), held);
        spaces.open(root.clone());
        // Draws and presents as the terminal does, for `ms` at least, till `done`.
        let present = |spaces: &mut Workspaces, ms: u64, done: &dyn Fn(&str) -> bool| {
            let started = Instant::now();
            loop {
                spaces.poll();
                let mut grid = Grid::new(100, 30, spaces.space().background());
                spaces.draw(&mut grid);
                spaces.presented();
                let text = grid.text();
                if started.elapsed().as_millis() >= u128::from(ms) && done(&text) {
                    return grid;
                }
                assert!(started.elapsed().as_secs() < 60, "{text}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        present(&mut spaces, 0, &|text| text.contains("notes.txt"));
        spaces.set_focused(false);
        let all = Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        };
        key(&mut spaces, Key::Char('p'), all);
        type_text(&mut spaces, "Git: Review Changes");
        key(&mut spaces, Key::Enter, Mods::default());
        let grid = present(&mut spaces, 400, &|text| text.contains("[Keep]"));
        let staged = || cellix_review::index_text(&root, Path::new("notes.txt"));
        let keep = |spaces: &mut Workspaces, grid: &Grid| {
            let (y, x) = (0..grid.height())
                .find_map(|y| {
                    let row = grid.row_text(y);
                    Some((y, row[..row.find("[Keep]")?].chars().count()))
                })
                .expect("Keep on the screen");
            click(spaces, MouseKind::Left, (x as u16 + 1, y));
        };
        keep(&mut spaces, &grid);
        present(&mut spaces, 200, &|_| true);
        assert_eq!(staged(), "first\n", "drawn behind another window");
        spaces.set_focused(true);
        spaces.choosing = true;
        for _ in 0..40 {
            spaces.poll();
            let mut grid = Grid::new(100, 30, spaces.space().background());
            spaces.draw(&mut grid);
            spaces.presented_frame();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        spaces.choosing = false;
        assert_eq!(spaces.state_wake(), None, "nothing waits under the chooser");
        keep(&mut spaces, &grid);
        present(&mut spaces, 200, &|_| true);
        assert_eq!(staged(), "first\n", "drawn under the chooser");
        let grid = present(&mut spaces, 400, &|text| text.contains("[Keep]"));
        keep(&mut spaces, &grid);
        present(&mut spaces, 0, &|text| text.contains("Staged"));
        assert_eq!(staged(), "second\n");
    }

    #[test]
    fn over_a_server_the_machines_name_keeps_a_gap_from_the_bars_items() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("api-server");
        fs::create_dir(&root).unwrap();
        let held: Starter = Box::new(move |root, size| {
            let app = App::new(root, size);
            let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            let remote = crate::client::Remote::in_process(core, &display)
                .expect("the server in this process takes its window");
            Workspace {
                space: Space::Remote(Box::new(remote)),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((160, 44), "dev-box".to_string(), held);
        spaces.open(root);
        let measure: Rc<dyn Measure> =
            Rc::new(cellix_render::FontMeasure::new(16, 50).with_type_row(36));
        spaces.resize_display(
            measure.clone(),
            cellix_wire::Display {
                cols: 160,
                rows: 44,
                ..cellix_wire::Display::default()
            },
        );
        let mut tail = None;
        for _ in 0..200 {
            spaces.poll();
            let mut grid = Grid::new(160, 44, spaces.space().background());
            spaces.draw(&mut grid);
            spaces.presented();
            tail = spaces.space().status_tail();
            if tail.is_some() && spaces.one_bar() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let tail = f32::from(tail.expect("the server's items"));
        assert!(spaces.one_bar(), "the name in the bar's row");
        let x = spaces.machine_x().expect("room for the name");
        let ends = x + spaces.text_width("dev-box");
        let air = crate::measures::columns(crate::measures::LINE_AIR, measure.as_ref()).unwrap();
        let gap =
            crate::measures::columns(crate::measures::STATUS_ITEM_GAP, measure.as_ref()).unwrap();
        let apart = tail + air - ends;
        assert!(
            apart >= gap - 0.01 && apart < gap + 1.0,
            "the name ends {apart} columns before the first ink can start; a gap is {gap}"
        );
    }

    /// What a layer covers isn't on the screen, so a frame taken in under it isn't
    /// acknowledged: a question that came as Notifications came up never counts as shown
    /// till the workspace is presented without the layer. A frame is taken in under the
    /// layer and the screen presented: its acknowledgement waits; the layer put away and the
    /// workspace presented, it goes (Codex's final recheck, 4).
    /// A resize the terminal reads in the same go as a press, after the loop sized the
    /// screen: the dialog's time starts again at the resize, so n in that read answers nothing
    /// that loses work, however long the dialog had stood before; n after it has stood again
    /// at the new size answers (Codex's recheck of 0163907a, 6).
    #[test]
    fn a_resize_in_the_read_of_a_press_starts_the_dialogs_time_again() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("api-server");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "one\n").unwrap();
        let cores: Rc<RefCell<Vec<Rc<RefCell<crate::server::Core>>>>> = Rc::default();
        let kept = cores.clone();
        let held: Starter = Box::new(move |root, size| {
            let mut app = App::new(root, size);
            app.arm_dialogs();
            let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
            kept.borrow_mut().push(core.clone());
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            let remote = crate::client::Remote::in_process(core, &display)
                .expect("the server in this process takes its window");
            Workspace {
                space: Space::Remote(Box::new(remote)),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), held);
        spaces.open(root.clone());
        spaces.space_mut().open(&root.join("notes.txt")).unwrap();
        // Polls a while, drawing and presenting as the terminal does.
        let settle = |spaces: &mut Workspaces| {
            for _ in 0..20 {
                spaces.poll();
                let (width, height) = spaces.size();
                let mut grid = Grid::new(width, height, spaces.space().background());
                spaces.draw(&mut grid);
                spaces.presented();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        settle(&mut spaces);
        key(&mut spaces, Key::Char('x'), Mods::default());
        settle(&mut spaces);
        key(
            &mut spaces,
            Key::Char('w'),
            Mods {
                ctrl: true,
                ..Mods::default()
            },
        );
        settle(&mut spaces);
        let core = cores.borrow()[0].clone();
        assert!(core.borrow().app().asking(), "Save changes? asked");
        std::thread::sleep(std::time::Duration::from_millis(350));
        // The resize and n in one read.
        spaces.resized();
        key(&mut spaces, Key::Char('n'), Mods::default());
        settle(&mut spaces);
        assert!(
            core.borrow().app().asking(),
            "n answered buttons the resize may have moved"
        );
        std::thread::sleep(std::time::Duration::from_millis(350));
        settle(&mut spaces);
        key(&mut spaces, Key::Char('n'), Mods::default());
        settle(&mut spaces);
        assert!(!core.borrow().app().asking(), "n answers once it's stood");
        assert_eq!(fs::read_to_string(root.join("notes.txt")).unwrap(), "one\n");
    }

    /// Workspaces over a server in this process whose dialogs wait, with notes.txt open and
    /// edited, and the server's core to look at.
    fn remote_with_an_edit() -> (
        tempfile::TempDir,
        PathBuf,
        Workspaces,
        Rc<std::cell::RefCell<crate::server::Core>>,
    ) {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("api-server");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "one\n").unwrap();
        let cores: Rc<RefCell<Vec<Rc<RefCell<crate::server::Core>>>>> = Rc::default();
        let kept = cores.clone();
        let held: Starter = Box::new(move |root, size| {
            let mut app = App::new(root, size);
            app.arm_dialogs();
            let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
            kept.borrow_mut().push(core.clone());
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            let remote = crate::client::Remote::in_process(core, &display)
                .expect("the server in this process takes its window");
            Workspace {
                space: Space::Remote(Box::new(remote)),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), held);
        spaces.open(root.clone());
        spaces.space_mut().open(&root.join("notes.txt")).unwrap();
        present_a_while(&mut spaces);
        key(&mut spaces, Key::Char('x'), Mods::default());
        present_a_while(&mut spaces);
        let core = cores.borrow()[0].clone();
        (dir, root, spaces, core)
    }

    /// A frame presented while input waits stays to be acknowledged, though the window draws
    /// itself again with no new one, or another workspace's: with three it's heard nothing of,
    /// a server sends no more, and the window stood still for good (codex-review on b5b3bd992,
    /// 3).
    #[test]
    fn a_held_frame_is_acknowledged_whatever_is_drawn_after_it() {
        for behind in [false, true] {
            let (dir, _root, mut spaces, core) = remote_with_an_edit();
            let draw = |spaces: &mut Workspaces| {
                spaces.poll();
                let (width, height) = spaces.size();
                let mut grid = Grid::new(width, height, spaces.space().background());
                spaces.draw(&mut grid);
                grid.text()
            };
            let comes = |spaces: &mut Workspaces, words: &str, tries: usize| {
                (0..tries).any(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    draw(spaces).contains(words)
                })
            };
            // Three taken in together, and the third presented with input waiting.
            for words in ["first said", "second said", "third said"] {
                core.borrow_mut().app_mut().say(words);
                assert!(comes(&mut spaces, words, 400), "{words}");
            }
            let shown = spaces.presented_frame();
            assert!(shown.workspace.is_some());
            spaces.hold(shown);
            // Then the window's own repaint, or another workspace's frame.
            if behind {
                let other = dunce::canonicalize(dir.path()).unwrap().join("other");
                fs::create_dir(&other).unwrap();
                let other = spaces.open(other);
                spaces.switch(other);
                for _ in 0..20 {
                    draw(&mut spaces);
                }
            }
            let again = spaces.presented_frame();
            assert_eq!(again.workspace.is_some(), behind);
            spaces.hold(again);
            if behind {
                spaces.switch(0);
            }
            core.borrow_mut().app_mut().say("fourth said");
            assert!(!comes(&mut spaces, "fourth said", 60), "three are out");
            spaces.acknowledge_held();
            assert!(comes(&mut spaces, "fourth said", 400), "behind {behind}");
        }
    }

    /// Polls a while, drawing and presenting as the terminal does.
    fn present_a_while(spaces: &mut Workspaces) {
        for _ in 0..20 {
            spaces.poll();
            let (width, height) = spaces.size();
            let mut grid = Grid::new(width, height, spaces.space().background());
            spaces.draw(&mut grid);
            spaces.presented();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn close_tab(spaces: &mut Workspaces) {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        key(spaces, Key::Char('w'), ctrl);
    }

    /// A dialog's time doesn't run while the terminal is behind another window or tab, though
    /// it goes on writing and presenting there: n in the read that brings it back answers
    /// nothing that loses work, however long the dialog stood hidden; n once it has stood
    /// again in front answers (Codex's review of bde23a36, 1; #138).
    #[test]
    fn a_dialogs_time_stops_while_the_terminal_is_hidden() {
        let (_dir, root, mut spaces, core) = remote_with_an_edit();
        close_tab(&mut spaces);
        present_a_while(&mut spaces);
        assert!(core.borrow().app().asking(), "Save changes? asked");
        spaces.set_focused(false);
        for _ in 0..4 {
            present_a_while(&mut spaces);
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        present_a_while(&mut spaces);
        // Back, and n in the same read.
        spaces.set_focused(true);
        key(&mut spaces, Key::Char('n'), Mods::default());
        present_a_while(&mut spaces);
        assert!(
            core.borrow().app().asking(),
            "n answered a dialog that stood hidden"
        );
        std::thread::sleep(std::time::Duration::from_millis(350));
        present_a_while(&mut spaces);
        key(&mut spaces, Key::Char('n'), Mods::default());
        present_a_while(&mut spaces);
        assert!(!core.borrow().app().asking(), "n answers once it's stood");
        assert_eq!(fs::read_to_string(root.join("notes.txt")).unwrap(), "one\n");
    }

    /// A local workspace's dialog stands seen from when the terminal presents it, as a
    /// remote one's does, not from when it was drawn: n after a draw that wasn't shown answers
    /// nothing that loses work; n once it has been presented 300 ms answers (Codex's review of
    /// bde23a36, 4; #138).
    #[test]
    fn a_local_workspaces_dialog_times_from_when_it_was_presented() {
        let (_dir, root, _) = projects();
        let mut spaces = spaces();
        spaces.open(root.clone());
        spaces.app_mut().arm_dialogs();
        spaces.app_mut().open(&root.join("notes.txt")).unwrap();
        key(&mut spaces, Key::Char('x'), Mods::default());
        close_tab(&mut spaces);
        assert!(spaces.app().asking(), "Save changes? asked");
        // Drawn, and not on the screen: the terminal is stuck writing, or it's hidden.
        screen(&spaces);
        std::thread::sleep(std::time::Duration::from_millis(350));
        key(&mut spaces, Key::Char('n'), Mods::default());
        assert!(spaces.app().asking(), "n answered a dialog never presented");
        present_a_while(&mut spaces);
        std::thread::sleep(std::time::Duration::from_millis(350));
        present_a_while(&mut spaces);
        key(&mut spaces, Key::Char('n'), Mods::default());
        assert!(!spaces.app().asking(), "n answers once it's stood");
        assert_eq!(
            fs::read_to_string(root.join("notes.txt")).unwrap(),
            "some notes\n"
        );
    }

    /// An answer goes by how long its dialog had stood when its key was read from the system,
    /// not when Cellix got round to sending it: n read 100 ms after the dialog was presented
    /// and held up 350 ms answers nothing that loses work; n read once it has stood answers
    /// (Codex's review of bde23a36, 2; #138).
    #[test]
    fn an_answer_goes_by_when_its_key_was_read_not_sent() {
        let (_dir, root, mut spaces, core) = remote_with_an_edit();
        close_tab(&mut spaces);
        spaces.poll();
        let (width, height) = spaces.size();
        let mut grid = Grid::new(width, height, spaces.space().background());
        spaces.draw(&mut grid);
        spaces.presented();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let read = Instant::now();
        // Held up in Cellix: a write that blocks, a busy batch.
        std::thread::sleep(std::time::Duration::from_millis(350));
        spaces.reading(Some(read));
        key(&mut spaces, Key::Char('n'), Mods::default());
        present_a_while(&mut spaces);
        assert!(
            core.borrow().app().asking(),
            "n read 100 ms in answered by when it was sent"
        );
        std::thread::sleep(std::time::Duration::from_millis(350));
        present_a_while(&mut spaces);
        spaces.reading(Some(Instant::now()));
        key(&mut spaces, Key::Char('n'), Mods::default());
        present_a_while(&mut spaces);
        assert!(
            !core.borrow().app().asking(),
            "n read once it stood answers"
        );
        assert_eq!(fs::read_to_string(root.join("notes.txt")).unwrap(), "one\n");
    }

    /// A dialog presented while input still waits to be read doesn't stand seen until a look
    /// finds none waiting: a loop held up writing reads late what was typed before the
    /// dialog showed, and that input mustn't have its time (claude-5 on #138, f).
    #[test]
    fn a_dialogs_time_starts_once_no_input_waits_after_it_was_presented() {
        let (_dir, _root, mut spaces, core) = remote_with_an_edit();
        close_tab(&mut spaces);
        spaces.poll();
        let (width, height) = spaces.size();
        let mut grid = Grid::new(width, height, spaces.space().background());
        spaces.draw(&mut grid);
        // Presented as the real loop does, with input waiting all the while.
        let frame = spaces.presented_frame();
        spaces.acknowledge(frame);
        std::thread::sleep(std::time::Duration::from_millis(350));
        spaces.poll();
        spaces.reading(Some(Instant::now()));
        key(&mut spaces, Key::Char('n'), Mods::default());
        spaces.poll();
        assert!(core.borrow().app().asking(), "no quiet look yet");
        spaces.no_input_waiting();
        std::thread::sleep(std::time::Duration::from_millis(350));
        spaces.poll();
        spaces.reading(Some(Instant::now()));
        key(&mut spaces, Key::Char('n'), Mods::default());
        spaces.poll();
        assert!(!core.borrow().app().asking(), "n answers once it's stood");
    }

    /// The dialog's time holds back only an answer that loses work, nothing else: a letter
    /// typed in the read that brings the terminal back reaches the file at once, and Escape
    /// answers a question the moment it's up (claude-5 on #138, e).
    #[test]
    fn only_an_answer_that_loses_work_waits_for_the_dialogs_time() {
        let (_dir, _root, mut spaces, core) = remote_with_an_edit();
        spaces.set_focused(false);
        present_a_while(&mut spaces);
        spaces.set_focused(true);
        key(&mut spaces, Key::Char('q'), Mods::default());
        present_a_while(&mut spaces);
        let (width, height) = spaces.size();
        let mut grid = Grid::new(width, height, spaces.space().background());
        spaces.draw(&mut grid);
        assert!(grid.text().contains("xqone"), "{}", grid.text());
        close_tab(&mut spaces);
        spaces.poll();
        key(&mut spaces, Key::Esc, Mods::default());
        present_a_while(&mut spaces);
        assert!(!core.borrow().app().asking(), "Escape answers at once");
    }

    /// A terminal that said it lost the front and nothing since: typing there means it's in
    /// front, so a dialog stands seen and takes its answer. One that has said before when it
    /// came back is waited for: keys a program sends to a pane nobody looks at answer nothing,
    /// however long the dialog stands, until a press or the terminal's word.
    #[test]
    fn a_dialog_behind_another_window_takes_no_typed_answer_until_its_back_in_front() {
        let stood = |spaces: &mut Workspaces| {
            present_a_while(spaces);
            std::thread::sleep(std::time::Duration::from_millis(350));
            present_a_while(spaces);
            spaces.reading(Some(Instant::now()));
            spaces.used(false);
            key(spaces, Key::Char('n'), Mods::default());
            present_a_while(spaces);
        };
        // It never says it came back.
        let (_dir, _root, mut spaces, core) = remote_with_an_edit();
        spaces.set_focused(false);
        spaces.used(false);
        close_tab(&mut spaces);
        stood(&mut spaces);
        assert!(!core.borrow().app().asking(), "typed in front, n answers");
        // It does, and hasn't.
        let (_dir, _root, mut spaces, core) = remote_with_an_edit();
        spaces.came_back();
        spaces.set_focused(false);
        close_tab(&mut spaces);
        stood(&mut spaces);
        stood(&mut spaces);
        assert!(
            core.borrow().app().asking(),
            "keys sent behind answer nothing"
        );
        // A press brings it to the front, and the dialog's time starts then.
        spaces.used(true);
        stood(&mut spaces);
        assert!(!core.borrow().app().asking(), "in front again, n answers");
    }

    #[test]
    fn a_frame_taken_under_a_layer_isnt_acknowledged() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("api-server");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "one\n").unwrap();
        let cores: Rc<RefCell<Vec<Rc<RefCell<crate::server::Core>>>>> = Rc::default();
        let kept = cores.clone();
        let held: Starter = Box::new(move |root, size| {
            let core = Rc::new(RefCell::new(crate::server::Core::new(
                App::new(root, size),
                None,
            )));
            kept.borrow_mut().push(core.clone());
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            let remote = crate::client::Remote::in_process(core, &display)
                .expect("the server in this process takes its window");
            Workspace {
                space: Space::Remote(Box::new(remote)),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((100, 30), "dev-box".to_string(), held);
        spaces.open(root.clone());
        spaces.space_mut().open(&root.join("notes.txt")).unwrap();
        let drawn = |spaces: &mut Workspaces| {
            let (width, height) = spaces.size();
            let mut grid = Grid::new(width, height, spaces.space().background());
            spaces.draw(&mut grid);
        };
        let held_ack = |spaces: &Workspaces| match spaces.space() {
            Space::Remote(remote) => remote.held_ack(),
            Space::Local(_) => None,
        };
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while held_ack(&spaces).is_none() {
            spaces.poll();
            assert!(Instant::now() < deadline, "no frame came");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drawn(&mut spaces);
        spaces.presented();
        assert_eq!(held_ack(&spaces), None, "presented, it's acknowledged");
        spaces.show_tab(Tab::Notifications);
        drawn(&mut spaces);
        spaces.presented();
        // The server writes under the layer: a frame comes and the screen is presented.
        let core = cores.borrow()[0].clone();
        core.borrow_mut()
            .app_mut()
            .handle(Event::Key(KeyEvent::plain(Key::Char('x'))));
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while held_ack(&spaces).is_none() {
            spaces.poll();
            assert!(Instant::now() < deadline, "no frame came under the layer");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drawn(&mut spaces);
        spaces.presented();
        assert!(
            held_ack(&spaces).is_some(),
            "a frame under the layer was acknowledged"
        );
        key(&mut spaces, Key::Esc, Mods::default());
        drawn(&mut spaces);
        spaces.presented();
        assert_eq!(held_ack(&spaces), None, "shown, it's acknowledged");
    }

    #[test]
    fn a_workspace_held_in_process_shows_what_its_app_draws() {
        use std::cell::RefCell;
        // Two copies of one project under the same name, so neither App writes the other's
        // state.
        let made = |dir: &Path| {
            let root = dir.join("api-server");
            fs::create_dir(&root).unwrap();
            let lines: String = (1..=80)
                .map(|n| format!("line {n} of the notes\n"))
                .collect();
            fs::write(root.join("notes.txt"), lines).unwrap();
            root
        };
        let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (local_root, held_root) = (made(here.path()), made(there.path()));
        let mut local = spaces();
        let held: Starter = Box::new(|root, size| {
            let core = crate::server::Core::new(App::new(root, size), None);
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            let remote = crate::client::Remote::in_process(Rc::new(RefCell::new(core)), &display)
                .expect("the server in this process takes its window");
            Workspace {
                space: Space::Remote(Box::new(remote)),
                server: None,
            }
        });
        let mut remote = Workspaces::new((100, 30), "dev-box".to_string(), held);
        local.open(local_root.clone());
        // A server always draws its spinner at step zero. Freeze the local
        // clock at that same step, including the grid's animation metadata.
        local.app_mut().turn_at = Some(0);
        if std::env::var("CELLIX_CURSOR_BLINK").as_deref() != Ok("0") {
            local.app_mut().keep_blink_time();
        }
        remote.open(held_root.clone());
        local
            .space_mut()
            .open(&local_root.join("notes.txt"))
            .unwrap();
        remote
            .space_mut()
            .open(&held_root.join("notes.txt"))
            .unwrap();
        let drawn = |spaces: &Workspaces| {
            let (width, height) = spaces.size();
            let mut grid = Grid::new(width, height, spaces.space().background());
            spaces.draw(&mut grid);
            grid
        };
        // The same, once the server has drawn what it was told: a press's frame may wait out
        // the server's pace.
        let same = |local: &mut Workspaces, remote: &mut Workspaces, what: &str| {
            local.poll();
            let want = drawn(local);
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            loop {
                remote.poll();
                let got = drawn(remote);
                // Presented, as the terminal does with what it drew: its frames acknowledged.
                remote.space_mut().presented();
                if got == want {
                    return;
                }
                if Instant::now() > deadline {
                    assert_eq!(got.text(), want.text(), "after {what}");
                    assert_eq!(got.cursor, want.cursor, "cursor after {what}");
                    assert_eq!(got.turn, want.turn, "spinner after {what}");
                    assert_eq!(got.paint, want.paint, "paint after {what}");
                    panic!("after {what}: the grids differ");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        // The two Timeline readers finish independently. Freezing the
        // reference on “Reading…” can leave the server permanently ahead
        // of it. Compare the full grids once the local git lookup returns.
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        loop {
            local.poll();
            let text = drawn(&local).text();
            if text.contains("Not committed yet") {
                break;
            }
            assert!(Instant::now() < deadline, "local Timeline: {text}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        same(&mut local, &mut remote, "opening the file");
        for spaces in [&mut local, &mut remote] {
            key(spaces, Key::Down, Mods::default());
            key(spaces, Key::Down, Mods::default());
            key(spaces, Key::End, Mods::default());
            type_text(spaces, " and more");
        }
        same(&mut local, &mut remote, "typing");
        let line = {
            let grid = drawn(&local);
            let y = (0..30)
                .find(|&y| grid.row_text(y).contains("line 9 of"))
                .expect("line 9 in view");
            spot(&grid, y, "line 9 of")
        };
        for spaces in [&mut local, &mut remote] {
            click(spaces, MouseKind::Left, line);
            click(spaces, MouseKind::Up, line);
        }
        same(&mut local, &mut remote, "a press");
        for spaces in [&mut local, &mut remote] {
            click(spaces, MouseKind::ScrollDown, line);
        }
        same(&mut local, &mut remote, "a wheel notch");
        // The palette is the window's own, and opens over the file in both.
        for spaces in [&mut local, &mut remote] {
            spaces.handle(Event::Key(KeyEvent::ctrl('p')));
        }
        same(&mut local, &mut remote, "the palette");
        for spaces in [&mut local, &mut remote] {
            key(spaces, Key::Esc, Mods::default());
            spaces.show_tab(Tab::Notifications);
        }
        same(&mut local, &mut remote, "Notifications covering the editor");
        assert!(drawn(&remote).text().contains("Notifications"));
        for spaces in [&mut local, &mut remote] {
            key(spaces, Key::Esc, Mods::default());
            spaces.handle(Event::Resize(102, 32));
        }
        assert!(matches!(remote.space(), Space::Remote(r) if !r.frame_fits()));
        same(
            &mut local,
            &mut remote,
            "closing Notifications and resizing",
        );
        assert!(matches!(remote.space(), Space::Remote(r) if r.frame_fits()));
    }

    /// A notification for the layer, `seconds` old, in the workspace in front.
    fn noted(spaces: &mut Workspaces, key: &str, title: &str, seconds: u64) {
        spaces.app_mut().inbox.note(crate::inbox::Waiting {
            occurrence: 0,
            kind: crate::inbox::Kind::Finished,
            key: key.to_string(),
            title: title.to_string(),
            detail: "Stand-in".to_string(),
            since: Instant::now() - std::time::Duration::from_secs(seconds),
            target: crate::inbox::Target::Session("Stand-in".to_string()),
        });
    }

    /// The layer's Notifications with `title` under the pointer, drawn: where its × is.
    fn pointed_close(spaces: &mut Workspaces, title: &str) -> (u16, u16) {
        let y = (0..spaces.size().1)
            .find(|y| screen(spaces).row_text(*y).contains(title))
            .unwrap_or_else(|| panic!("{title} not listed:\n{}", screen(spaces).text()));
        click(spaces, MouseKind::Move, (20, y));
        let row = screen(spaces).row_text(y);
        let at = row.rfind('×').unwrap_or_else(|| panic!("no × on {row:?}"));
        (row[..at].chars().count() as u16, y)
    }

    /// Three workspaces open, each its own folder, and the layer's Workspaces in front.
    fn three_open() -> (tempfile::TempDir, Workspaces, [PathBuf; 3]) {
        let dir = tempfile::tempdir().unwrap();
        let roots = ["alpha", "beta", "gamma"].map(|name| {
            let root = dir.path().join(name);
            fs::create_dir(&root).unwrap();
            root
        });
        let mut spaces = spaces();
        for root in &roots {
            spaces.open(root.clone());
        }
        spaces.show_tab(Tab::Workspaces);
        (dir, spaces, roots)
    }

    /// Where each card's Stop is drawn, in the cards' order.
    fn stops(spaces: &Workspaces) -> Vec<(u16, u16)> {
        let grid = screen(spaces);
        let mut found = Vec::new();
        for y in 0..grid.height() {
            let row = grid.row_text(y);
            for (at, _) in row.match_indices("Stop") {
                found.push((row[..at].chars().count() as u16 + 1, y));
            }
        }
        found
    }

    /// A press on the layer's Notifications acts on the row the person saw, or on nothing: one
    /// that came after the frame they saw, pushing it down, never takes the press meant for it
    /// (claude-5, for 0.39.2).
    #[test]
    fn a_layer_notification_press_acts_on_the_row_that_was_drawn_or_on_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("api");
        fs::create_dir(&root).unwrap();
        let mut spaces = spaces();
        spaces.open(root);
        noted(&mut spaces, "first", "First finished", 60);
        spaces.show_tab(Tab::Notifications);
        let at = pointed_close(&mut spaces, "First finished");
        noted(&mut spaces, "second", "Second finished", 0);
        click(&mut spaces, MouseKind::Left, at);
        click(&mut spaces, MouseKind::Up, at);
        let keys = |spaces: &Workspaces| -> Vec<String> {
            (spaces.app().inbox.items.iter())
                .map(|w| w.key.clone())
                .collect()
        };
        assert_eq!(keys(&spaces), ["first", "second"], "nothing went");
        // Drawn again, the press goes to the row shown.
        screen(&spaces);
        click(&mut spaces, MouseKind::Left, at);
        click(&mut spaces, MouseKind::Up, at);
        assert_eq!(keys(&spaces), ["first"]);
    }

    /// A card's Stop acts on the workspace whose card the person saw, or on none: one closed
    /// after the frame they saw, which moved the next card under the pointer, never has the
    /// press stop that one (claude-5, for 0.39.2).
    #[test]
    fn a_cards_stop_acts_on_the_card_that_was_drawn_or_on_none() {
        let (_dir, mut spaces, [alpha, beta, gamma]) = three_open();
        let drawn = stops(&spaces);
        assert_eq!(drawn.len(), 3, "a Stop on each card");
        let beta_stop = drawn[1];
        // The first closes before the press, and isn't drawn: the next cards move up.
        spaces.stop_from_layer(0);
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(spaces.find(&alpha).is_none());
        assert!(
            spaces.find(&beta).is_some(),
            "the card seen is elsewhere now"
        );
        assert!(
            spaces.find(&gamma).is_some(),
            "and not the one that moved under it"
        );
    }

    /// A layer drawn and not written, as under a scroll, shows nobody its rows: a press goes by
    /// the ones on the screen, till the new ones are written (codex-review on d84ae682a).
    #[test]
    fn a_layer_that_was_drawn_and_never_written_takes_no_press_for_its_new_rows() {
        let (_dir, mut spaces, [alpha, beta, gamma]) = three_open();
        let beta_stop = stops(&spaces)[1];
        spaces.stop_from_layer(0);
        let (width, height) = spaces.size();
        let mut grid = Grid::new(width, height, spaces.app().background());
        spaces.draw(&mut grid);
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(spaces.find(&alpha).is_none());
        assert!(spaces.find(&beta).is_some() && spaces.find(&gamma).is_some());
        assert_eq!(spaces.app().message_for_test(), crate::above::CHANGED);
        spaces.draw(&mut grid);
        spaces.presented();
        let first = stops(&spaces)[0];
        click(&mut spaces, MouseKind::Left, first);
        click(&mut spaces, MouseKind::Up, first);
        assert!(spaces.find(&beta).is_none(), "written, its Stop takes it");
        assert!(spaces.find(&gamma).is_some());
    }

    /// A card's Stop acts on what Stop would end there as the card was drawn, each session by
    /// its own identity, jobs and helpers too, not the agents' names its lines show: a job
    /// started there since takes no Stop, nothing asked, and says so; drawn again, it does
    /// (claude-5's 9, #107).
    #[cfg(unix)]
    #[test]
    fn a_cards_stop_takes_nothing_started_there_since_the_card_was_drawn() {
        let (_dir, mut spaces, [_, beta, _]) = three_open();
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        let at = spaces.find(&beta).unwrap();
        spaces.list[at]
            .space
            .start_session("first", &argv, &[], &beta);
        let front = spaces.active;
        let beta_stop = stops(&spaces)[1];
        // A job comes in beta after the frame the person saw. It's no agent, so the card's
        // lines are as they were.
        spaces.list[at]
            .space
            .start_session("second", &argv, &[], &beta);
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(
            !spaces.list[at].space.asking(),
            "nothing asked for a card that wasn't drawn"
        );
        assert_eq!(spaces.active, front, "the layer stays where it was");
        assert_eq!(spaces.app().message_for_test(), crate::above::CHANGED);
        // Drawn again, its Stop asks, naming both.
        screen(&spaces);
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(spaces.list[at].space.asking(), "asked");
        let text = screen(&spaces).text();
        assert!(text.contains("first and second"), "{text}");
        for workspace in &mut spaces.list {
            workspace.space.stop_sessions();
        }
    }

    /// A card's Stop asks about what the card showed, and the question is bound to it: a job
    /// another window starts while it's up isn't stopped by the person's Stop and Quit, which
    /// stops nothing and asks again, naming it (claude-5's 9, #107).
    #[cfg(unix)]
    #[test]
    fn a_cards_stop_question_stops_nothing_started_while_it_was_up() {
        let (_dir, mut spaces, [_, beta, _]) = three_open();
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        let at = spaces.find(&beta).unwrap();
        spaces.list[at]
            .space
            .start_session("first", &argv, &[], &beta);
        let beta_stop = stops(&spaces)[1];
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(spaces.list[at].space.asking(), "asked about the job");
        assert_eq!(spaces.active, at, "in beta, with its question");
        // Another window on beta starts a job while the question is up.
        spaces.list[at]
            .space
            .start_session("second", &argv, &[], &beta);
        let press = button(&screen(&spaces), "Stop and Quit");
        click(&mut spaces, MouseKind::Left, press);
        click(&mut spaces, MouseKind::Up, press);
        assert!(spaces.find(&beta).is_some(), "beta stays open");
        assert_eq!(
            spaces.list[at].space.stop_set(),
            ["first", "second"],
            "nothing stopped"
        );
        assert!(spaces.list[at].space.asking(), "asked again");
        let text = screen(&spaces).text();
        assert!(
            text.contains("first and second"),
            "naming what came: {text}"
        );
        for workspace in &mut spaces.list {
            workspace.space.stop_sessions();
        }
    }

    /// Where `words` are first drawn on `grid`.
    fn button(grid: &Grid, words: &str) -> (u16, u16) {
        (0..grid.height())
            .find_map(|y| {
                let row = grid.row_text(y);
                let at = row.find(words)?;
                Some((row[..at].chars().count() as u16 + 1, y))
            })
            .unwrap_or_else(|| panic!("no {words:?}:\n{}", grid.text()))
    }

    /// A card's Stop under a card that came there 100 ms before the press doesn't take it; once
    /// that card has stood there `DIALOG_ARM`, it does (claude-5, for 0.39.2).
    #[test]
    fn a_card_that_moved_under_the_pointer_takes_no_stop_at_once() {
        let (_dir, mut spaces, [_, beta, gamma]) = three_open();
        let beta_stop = stops(&spaces)[1];
        spaces.stop_from_layer(0);
        // The layer goes by the clock of the workspace in front, whose dialogs wait as the
        // binary's do.
        let clock = spaces.app_mut().stop_clock();
        spaces.app_mut().arm_dialogs();
        // Drawn: gamma's card is where beta's was.
        assert_eq!(stops(&spaces)[1], beta_stop);
        clock.advance(std::time::Duration::from_millis(100));
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(
            spaces.find(&gamma).is_some(),
            "nothing stops 100 ms after it came"
        );
        assert!(spaces.find(&beta).is_some());
        clock.advance(crate::app::DIALOG_ARM);
        screen(&spaces);
        click(&mut spaces, MouseKind::Left, beta_stop);
        click(&mut spaces, MouseKind::Up, beta_stop);
        assert!(
            spaces.find(&gamma).is_none(),
            "once it has stood there, its Stop takes"
        );
        assert!(spaces.find(&beta).is_some());
    }

    /// A layer over a workspace's card hides it: once the layer is gone, the card stands its
    /// time again before its buttons answer, as a card that has just come does (claude-5, b).
    #[test]
    #[cfg(unix)]
    fn a_card_under_the_layer_waits_again_once_the_layer_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("api");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "remember the milk\n").unwrap();
        let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
        let mut spaces = spaces();
        spaces.open(root.clone());
        let clock = spaces.app_mut().stop_clock();
        spaces.app_mut().arm_dialogs();
        spaces
            .app_mut()
            .start_acp("Fake ACP", &format!("python3 -I {fake}"));
        let index = spaces.app_mut().tabs_for_test() - 1;
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        let mut prompted = false;
        while !spaces.app().acp_ask_for_test(index).1 {
            assert!(Instant::now() < deadline, "the ask never came");
            if !prompted {
                prompted = (spaces.app_mut()).acp_prompt_for_test(index, "please edit the notes");
            }
            spaces.app_mut().poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let grid = screen(&spaces);
        let row = (0..grid.height())
            .rev()
            .find(|y| grid.row_text(*y).contains("[Deny]"));
        let y = row.unwrap_or_else(|| panic!("no Deny:\n{}", grid.text()));
        let x = grid.row_text(y).find("[Deny]").unwrap();
        let x = grid.row_text(y)[..x].chars().count() as u16 + 1;
        clock.advance(crate::app::DIALOG_ARM);
        // The layer over it, drawn; then gone, drawn again.
        spaces.show_tab(Tab::Notifications);
        screen(&spaces);
        spaces.layer = None;
        let grid = screen(&spaces);
        assert!(grid.row_text(y).contains("[Deny]"), "{}", grid.text());
        click(&mut spaces, MouseKind::Left, (x, y));
        click(&mut spaces, MouseKind::Up, (x, y));
        for _ in 0..20 {
            spaces.app_mut().poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(spaces.app().acp_ask_for_test(index).1, "answered at once");
        assert_eq!(
            spaces.app().message_for_test().as_str(),
            crate::app::CARD_JUST_CAME
        );
        // Stood again: its Deny answers.
        clock.advance(crate::app::DIALOG_ARM);
        screen(&spaces);
        click(&mut spaces, MouseKind::Left, (x, y));
        click(&mut spaces, MouseKind::Up, (x, y));
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while spaces.app().acp_ask_for_test(index).1 {
            assert!(Instant::now() < deadline, "never answered");
            spaces.app_mut().poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            fs::read_to_string(root.join("notes.txt")).unwrap(),
            "remember the milk\n"
        );
    }

    /// On the terminal layer's Notifications, an ACP agent's permission offers no Allow or Deny
    /// in 0.39.2, hovered or not: its button opens the tab, where its card is (claude-5, for
    /// 0.39.2).
    /// Starts the stand-in ACP agent in a workspace, with `plan` left for it (`fake_acp.py`),
    /// and waits for it to ask.
    fn acp_asking(plan: &str) -> (tempfile::TempDir, Workspaces, usize) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("api");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "remember the milk\n").unwrap();
        fs::write(root.join("fake_acp_plan.json"), plan).unwrap();
        let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
        let mut spaces = spaces();
        spaces.open(root);
        spaces
            .app_mut()
            .start_acp("Fake ACP", &format!("python3 -I {fake}"));
        let index = spaces.app_mut().tabs_for_test() - 1;
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        let mut prompted = false;
        while !spaces.app().acp_ask_for_test(index).1 {
            assert!(Instant::now() < deadline, "the ask never came");
            if !prompted {
                prompted = (spaces.app_mut()).acp_prompt_for_test(index, "please edit the notes");
            }
            spaces.app_mut().poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        (dir, spaces, index)
    }

    /// A real terminal over a server, as it goes now (#185, codex-106 and claude-1 on
    /// a4eb92de): the ask's card shown and stood, the layer up and put away, Cellix behind
    /// another window, and back with a press but no word that it came back. That press grants
    /// nothing; the screen it brings back is still, and once Allow has stood its time there,
    /// with nothing else pressed, it answers.
    #[test]
    #[cfg(unix)]
    fn over_a_server_allow_answers_after_a_lost_return_once_it_has_stood() {
        use std::cell::RefCell;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("api");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.txt"), "remember the milk\n").unwrap();
        fs::write(root.join("fake_acp_plan.json"), COMMAND_PLAN).unwrap();
        let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
        type Held = (Rc<RefCell<crate::server::Core>>, crate::clock::Clock);
        let held: Rc<RefCell<Vec<Held>>> = Rc::default();
        let kept = held.clone();
        let start: Starter = Box::new(move |root, size| {
            let mut app = App::new(root, size);
            let clock = app.stop_clock();
            app.arm_dialogs();
            let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
            kept.borrow_mut().push((core.clone(), clock));
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..cellix_wire::Display::default()
            };
            let remote = crate::client::Remote::in_process(core, &display)
                .expect("the server in this process takes its window");
            Workspace {
                space: Space::Remote(Box::new(remote)),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((131, 34), "dev-box".to_string(), start);
        spaces.open(root.clone());
        let (core, clock) = held.borrow()[0].clone();
        // Draws and presents for `ms`, as the terminal does, with nothing pressed.
        let settle = |spaces: &mut Workspaces, ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            loop {
                core.borrow_mut().app_mut().poll();
                spaces.poll();
                let mut grid = Grid::new(131, 34, spaces.space().background());
                spaces.draw(&mut grid);
                spaces.presented();
                std::thread::sleep(Duration::from_millis(10));
                if Instant::now() >= until {
                    break;
                }
            }
        };
        // The screen's words, drawn on the server's own background.
        let drawn = |spaces: &Workspaces| {
            let mut grid = Grid::new(131, 34, spaces.space().background());
            spaces.draw(&mut grid);
            grid.text()
        };
        settle(&mut spaces, 100);
        (core.borrow_mut().app_mut()).start_acp("Fake ACP", &format!("python3 -I {fake}"));
        let index = core.borrow().app().tabs_for_test() - 1;
        let asking =
            |core: &Rc<RefCell<crate::server::Core>>| core.borrow().app().acp_ask_for_test(index).1;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut prompted = false;
        let allow = loop {
            assert!(Instant::now() < deadline, "no Allow:\n{}", drawn(&spaces));
            if !prompted {
                prompted = (core.borrow_mut().app_mut())
                    .acp_prompt_for_test(index, "please edit the notes");
            }
            settle(&mut spaces, 20);
            let text = drawn(&spaces);
            let found = (text.lines().enumerate()).find_map(|(y, row)| {
                let x = row[..row.find("[Allow]")?].chars().count();
                Some((x as u16 + 2, y as u16))
            });
            if let (true, Some(found)) = (asking(&core), found) {
                break found;
            }
        };
        let notes = || fs::read_to_string(root.join("notes.txt")).unwrap();
        // Stood its time in front; then the layer up and put away.
        clock.advance(crate::app::DIALOG_ARM * 3);
        settle(&mut spaces, 700);
        spaces.show_tab(Tab::Notifications);
        settle(&mut spaces, 200);
        spaces.layer = None;
        settle(&mut spaces, 200);
        // Behind another window a while; back with a press, its FocusIn lost, read as a return
        // as the terminal reads it.
        spaces.set_focused(false);
        settle(&mut spaces, 100);
        clock.advance(Duration::from_secs(1));
        settle(&mut spaces, 100);
        spaces.used(true);
        click(&mut spaces, MouseKind::Left, allow);
        click(&mut spaces, MouseKind::Up, allow);
        settle(&mut spaces, 300);
        assert!(asking(&core), "the returning press took nothing");
        assert_eq!(notes(), "remember the milk\n");
        // A still screen: Allow stands its time, and lights, with nothing pressed.
        clock.advance(crate::app::DIALOG_ARM * 2);
        settle(&mut spaces, 1200);
        // Lit, Allow stands its own time before it's taken (`RowsShown::before`).
        clock.advance(crate::app::DIALOG_ARM);
        click(&mut spaces, MouseKind::Left, allow);
        click(&mut spaces, MouseKind::Up, allow);
        let deadline = Instant::now() + Duration::from_secs(30);
        while notes() == "remember the milk\n" {
            assert!(
                Instant::now() < deadline,
                "Allow, stood after the return, answered nothing:\n{}",
                drawn(&spaces)
            );
            settle(&mut spaces, 20);
        }
    }

    /// The ask's row on the layer, hovered: where it is, and its Allow and Deny, if drawn.
    fn hovered_ask(spaces: &mut Workspaces, index: usize) -> (Rect, Option<Rect>, Option<Rect>) {
        spaces.show_tab(Tab::Notifications);
        let shown = (spaces.app()).listed_key(&spaces.app().acp_ask_for_test(index).0);
        let laid = spaces.lay_out_layer(None);
        let row = laid.spots.iter().find_map(|(rect, hit)| match hit {
            LayerHit::Attend(row) if row.key == shown => Some(*rect),
            _ => None,
        });
        let row = row.unwrap_or_else(|| panic!("its row isn't listed"));
        click(spaces, MouseKind::Move, (row.x + 2, row.y));
        let laid = spaces.lay_out_layer(None);
        let button = |allow: bool| {
            laid.spots.iter().find_map(|(rect, hit)| match hit {
                LayerHit::Answer(_, answer) if answer.allow == allow => Some(*rect),
                _ => None,
            })
        };
        (row, button(true), button(false))
    }

    /// A row's band under the pointer stands on the row's own two rows, its top a little under
    /// the row's, so the heading over a group's first row keeps its air. It reached 0.12 of a
    /// row above them and ended 0.08 short, and the tour's heading stood 7 px from it, its "you
    /// are here" pill touching it; on the rows' own top, the pill stood 6 px off. It starts 2 to
    /// 3.5 px lower at the tour's 56 px rows, for the 8 the person's rule wants, its foot on the
    /// next row's top (#172's scenes, ui-expert, claude-1, 2026-12-23).
    #[test]
    #[cfg(unix)]
    fn a_pointed_rows_band_stands_on_its_own_two_rows() {
        use cellix_render::{FontMeasure, Paint, UNIT};
        let (_dir, mut spaces, index) = acp_asking(COMMAND_PLAN);
        spaces
            .app_mut()
            .set_measure(Rc::new(FontMeasure::new(17, 36)));
        let (row, _, _) = hovered_ask(&mut spaces, index);
        let grid = screen(&spaces);
        let hover = spaces.theme().row_hover;
        let band = grid.paint.iter().find_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == hover => Some(*bounds),
            _ => None,
        });
        let band = band.unwrap_or_else(|| panic!("no band:\n{}", grid.text()));
        let top = i32::from(row.y) * UNIT;
        let under = (band.y - top) as f32 / UNIT as f32 * 56.0;
        assert!(
            (2.0..=3.5).contains(&under),
            "{under} px under its row's top at 56 px rows"
        );
        assert_eq!(
            band.y + band.h,
            top + 2 * UNIT,
            "its foot on the next row's top"
        );
    }

    /// The stand-in's plan for a command it asks to run (`fake_acp.py`).
    const COMMAND_PLAN: &str = r#"{"call": {"kind": "execute", "title": "Run the cleanup",
        "rawInput": {"command": "make clean"}, "locations": []}}"#;

    /// A command opening with a combining mark, which a grid drops where nothing stands before
    /// it, is drawn on its row with the mark as its escape, so what Allow grants is what the
    /// row shows (codex-106 on e5e830bc, 1).
    #[test]
    #[cfg(unix)]
    fn a_mark_the_grid_would_drop_is_shown_as_its_escape_on_the_row() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        let plan = r#"{"call": {"kind": "execute", "title": "Run the cleanup",
            "rawInput": {"command": "\u0301make clean"}, "locations": []}}"#;
        let (_dir, mut spaces, index) = acp_asking(plan);
        let (row, allow, _) = hovered_ask(&mut spaces, index);
        let grid = screen(&spaces);
        assert!(
            grid.row_text(row.y + 1).contains("<U+0301>make clean"),
            "the mark as its escape:\n{}",
            grid.text()
        );
        assert!(allow.is_some(), "seen, so allowed:\n{}", grid.text());
    }

    /// With the row's Allow switched off, as a release may ship it, a command's row offers
    /// Deny and Go to Tab and names no request, and its owner refuses an Allow sent anyway
    /// (claude-1). On, the same row offers Allow (`an_acp_command_row_on_the_layer_answers_once_its_button_has_stood`).
    #[test]
    #[cfg(unix)]
    fn a_rows_allow_switched_off_leaves_deny_and_go_to_tab() {
        let _off = crate::app::RowAllows::set(false);
        let (_dir, mut spaces, index) = acp_asking(COMMAND_PLAN);
        let (row, allow, deny) = hovered_ask(&mut spaces, index);
        let grid = screen(&spaces);
        assert!(allow.is_none(), "no Allow:\n{}", grid.text());
        assert!(deny.is_some(), "Deny:\n{}", grid.text());
        assert!(
            grid.row_text(row.y).contains("Go to Tab"),
            "{}",
            grid.text()
        );
        assert!(
            !grid.text().contains("make clean"),
            "names no request:\n{}",
            grid.text()
        );
    }

    /// A window with the row's Allow switched off, under a server of the same minor with it on
    /// that sent the command and offered Allow: the row draws neither, and its Deny answers
    /// what the row was drawn from, as sent (claude-1; codex-106 on a2c1443f, 1). On, the same
    /// row draws both.
    #[test]
    fn a_window_switched_off_draws_no_request_and_no_allow_from_a_server_with_it_on() {
        let dir = tempfile::tempdir().unwrap();
        let app: Space = App::new(dir.path().to_path_buf(), (150, 30)).into();
        let asked = crate::inbox::Asked {
            words: vec!["Fake ACP asks to run a command".into(), "make clean".into()],
            allow_once: true,
            reject_once: true,
        };
        let rows = [Listed {
            root: dir.path().to_path_buf(),
            place: "api".into(),
            here: true,
            answerable: false,
            asked: asked.clone(),
            item: crate::inbox::Waiting {
                occurrence: 3,
                kind: crate::inbox::Kind::Permission,
                key: "ask:a".into(),
                title: "Fake ACP asks".into(),
                detail: String::new(),
                since: Instant::now(),
                target: crate::inbox::Target::Session("Fake ACP".into()),
            },
        }];
        let shown = Shown {
            machine_name: "dev-box",
            desktop: false,
            cards: &[],
            counted: true,
            rows: &rows,
            compass: app.compass(),
            here: app.root(),
            back: "api",
            untracked: &[],
            now: Instant::now(),
            said: None,
        };
        let measure = app.measure();
        let look = (app.theme(), measure.as_ref());
        let area = Rect::new(0, 0, 150, 30);
        let drawn = |on: bool| {
            let _switch = crate::app::RowAllows::set(on);
            let mut layer = Layer::new(Tab::Notifications);
            let laid = crate::above::draw(None, area, (&layer, &shown), look);
            let row = laid.spots.iter().find_map(|(rect, hit)| match hit {
                LayerHit::Attend(_) => Some(*rect),
                _ => None,
            });
            let row = row.expect("its row");
            layer.hover = Some((row.x + 2, row.y));
            let mut grid = Grid::new(150, 30, Style::default());
            let laid = crate::above::draw(Some(&mut grid), area, (&layer, &shown), look);
            let answers: Vec<_> = (laid.spots.into_iter())
                .filter_map(|(_, hit)| match hit {
                    LayerHit::Answer(_, answer) => Some(answer),
                    _ => None,
                })
                .collect();
            (grid.text(), answers)
        };
        let (text, answers) = drawn(true);
        assert!(text.contains("make clean"), "on:\n{text}");
        assert!(answers.iter().any(|a| a.allow), "on: Allow\n{text}");
        let (text, answers) = drawn(false);
        assert!(!text.contains("make clean"), "off:\n{text}");
        assert!(!answers.iter().any(|a| a.allow), "off: no Allow\n{text}");
        let deny = answers.iter().find(|a| !a.allow).expect("off: Deny");
        assert_eq!(deny.shown, asked.shown(), "what the server sent");
    }

    /// While a list may not Allow, as 0.40 ships it, a row that asks says where Allow is, on
    /// its second line, and its badge says ASKS, not APPROVE: nothing on the list approves
    /// (claude-1 on ui-expert's review of #172's scenes). A row that asks nothing here keeps
    /// what it had, and so does every row with Allow on.
    #[test]
    fn a_row_that_asks_says_where_its_allow_is_while_the_list_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let app: Space = App::new(dir.path().to_path_buf(), (150, 30)).into();
        let waiting = |kind, key: &str, title: &str| crate::inbox::Waiting {
            occurrence: 3,
            kind,
            key: key.into(),
            title: title.into(),
            detail: String::new(),
            since: Instant::now(),
            target: crate::inbox::Target::Session(title.into()),
        };
        let listed = |asked, item| Listed {
            root: dir.path().to_path_buf(),
            place: "api".into(),
            here: true,
            answerable: false,
            asked,
            item,
        };
        let asked = crate::inbox::Asked {
            words: vec!["Fake ACP asks to run a command".into(), "make clean".into()],
            allow_once: true,
            reject_once: true,
        };
        let rows = [
            listed(
                asked,
                waiting(crate::inbox::Kind::Permission, "ask:a", "Fake ACP asks"),
            ),
            listed(
                Default::default(),
                waiting(
                    crate::inbox::Kind::Permission,
                    "hook:b",
                    "Claude Code wants Bash",
                ),
            ),
            listed(
                Default::default(),
                waiting(crate::inbox::Kind::Finished, "done:c", "Codex finished"),
            ),
        ];
        let shown = Shown {
            machine_name: "dev-box",
            desktop: false,
            cards: &[],
            counted: true,
            rows: &rows,
            compass: app.compass(),
            here: app.root(),
            back: "api",
            untracked: &[],
            now: Instant::now(),
            said: None,
        };
        let measure = app.measure();
        let look = (app.theme(), measure.as_ref());
        let area = Rect::new(0, 0, 150, 30);
        let drawn = |on: bool| -> Vec<String> {
            let _switch = crate::app::RowAllows::set(on);
            let layer = Layer::new(Tab::Notifications);
            let mut grid = Grid::new(150, 30, Style::default());
            crate::above::draw(Some(&mut grid), area, (&layer, &shown), look);
            grid.text().lines().map(str::to_string).collect()
        };
        let under = |lines: &[String], title: &str| -> (String, String) {
            let at = (lines.iter().position(|line| line.contains(title)))
                .unwrap_or_else(|| panic!("no {title}:\n{}", lines.join("\n")));
            (lines[at].clone(), lines[at + 1].clone())
        };
        const NOTE: &str = "Allow it on its card";
        let lines = drawn(false);
        let all = lines.join("\n");
        let (row, second) = under(&lines, "Fake ACP asks");
        assert!(
            row.contains("ASKS") && !row.contains("APPROVE"),
            "off:\n{all}"
        );
        assert!(second.contains(NOTE), "off, its second line:\n{all}");
        let (row, second) = under(&lines, "Claude Code wants Bash");
        assert!(row.contains("ASKS"), "off, nothing approves here:\n{all}");
        assert!(!second.contains(NOTE), "off, it asks nothing here:\n{all}");
        let (row, second) = under(&lines, "Codex finished");
        assert!(
            row.contains("DONE") && !second.contains(NOTE),
            "off:\n{all}"
        );
        assert_eq!(all.matches(NOTE).count(), 1, "off:\n{all}");
        let lines = drawn(true);
        let all = lines.join("\n");
        let (row, second) = under(&lines, "Fake ACP asks");
        assert!(
            row.contains("APPROVE") && !row.contains("ASKS"),
            "on:\n{all}"
        );
        assert!(second.contains("make clean"), "on, the command:\n{all}");
        assert!(!all.contains(NOTE) && !all.contains("ASKS"), "on:\n{all}");
    }

    /// A row's second line reads on the band under the pointer, in both themes: where the dim
    /// words are, "Allow it on its card" or a detail, at 4.5 to 1 at least. Light, the quiet
    /// words' grey stood 4.15 to 1 on the band (ui-expert on #172's retaken scenes).
    #[test]
    fn a_rows_second_line_reads_on_the_band_under_the_pointer() {
        use cellix_components::theme::{Theme, contrast};
        use cellix_render::{FontMeasure, Paint};
        let dir = tempfile::tempdir().unwrap();
        let app: Space = App::new(dir.path().to_path_buf(), (150, 30)).into();
        let waiting = |kind, key: &str, title: &str, detail: &str| crate::inbox::Waiting {
            occurrence: 3,
            kind,
            key: key.into(),
            title: title.into(),
            detail: detail.into(),
            since: Instant::now(),
            target: crate::inbox::Target::Session(title.into()),
        };
        let listed = |asked, item| Listed {
            root: dir.path().to_path_buf(),
            place: "api".into(),
            here: true,
            answerable: false,
            asked,
            item,
        };
        let asked = crate::inbox::Asked {
            words: vec!["Fake ACP asks to run a command".into(), "make clean".into()],
            allow_once: true,
            reject_once: true,
        };
        let rows = [
            listed(
                asked,
                waiting(crate::inbox::Kind::Permission, "ask:a", "Fake ACP asks", ""),
            ),
            listed(
                Default::default(),
                waiting(
                    crate::inbox::Kind::Finished,
                    "done:c",
                    "Turn finished",
                    "Codex, in src/lib.rs",
                ),
            ),
        ];
        let shown = Shown {
            machine_name: "dev-box",
            desktop: false,
            cards: &[],
            counted: true,
            rows: &rows,
            compass: app.compass(),
            here: app.root(),
            back: "api",
            untracked: &[],
            now: Instant::now(),
            said: None,
        };
        let measure = FontMeasure::new(17, 36);
        let area = Rect::new(0, 0, 150, 30);
        for name in ["light", "dark"] {
            let theme = Theme::named(Some(name));
            let look = (&theme, &measure as &dyn Measure);
            for (title, second) in [
                ("Fake ACP asks", "Allow it on its card"),
                ("Turn finished", "Codex, in src/lib.rs"),
            ] {
                let mut layer = Layer::new(Tab::Notifications);
                let mut grid = Grid::new(150, 30, Style::default());
                crate::above::draw(Some(&mut grid), area, (&layer, &shown), look);
                let at = (0..30).find(|y| grid.row_text(*y).contains(title));
                let y = at.unwrap_or_else(|| panic!("no {title}:\n{}", grid.text()));
                layer.hover = Some((10, y));
                let mut grid = Grid::new(150, 30, Style::default());
                crate::above::draw(Some(&mut grid), area, (&layer, &shown), look);
                let colour = grid.paint.iter().find_map(|p| match p {
                    Paint::Text { text, color, .. } if text == second => Some(*color),
                    _ => None,
                });
                let colour = colour.unwrap_or_else(|| panic!("{name}: no {second:?} painted"));
                let ratio = contrast(colour, theme.row_hover);
                assert!(
                    ratio >= 4.5,
                    "{name}: {second:?} at {ratio:.2} to 1 on the band"
                );
            }
        }
    }

    /// Forty columns, a finished turn, and an answer that couldn't be confirmed: the warning
    /// keeps the title's room, before Clear finished and the title itself, and no row moves
    /// for it (codex-106 on a2c1443f, 3).
    #[test]
    fn a_narrow_layer_keeps_the_warning_before_its_title_and_buttons() {
        let dir = tempfile::tempdir().unwrap();
        let app: Space = App::new(dir.path().to_path_buf(), (40, 30)).into();
        let rows = [Listed {
            root: dir.path().to_path_buf(),
            place: "api".into(),
            here: true,
            answerable: false,
            asked: crate::inbox::Asked::default(),
            item: crate::inbox::Waiting {
                occurrence: 3,
                kind: crate::inbox::Kind::Finished,
                key: "done:a".into(),
                title: "Claude Code finished".into(),
                detail: String::new(),
                since: Instant::now(),
                target: crate::inbox::Target::Session("Claude Code".into()),
            },
        }];
        let measure = app.measure();
        let look = (app.theme(), measure.as_ref());
        let layer = Layer::new(Tab::Notifications);
        let area = Rect::new(0, 0, 40, 30);
        let drawn = |said| {
            let shown = Shown {
                machine_name: "dev-box",
                desktop: false,
                cards: &[],
                counted: true,
                rows: &rows,
                compass: app.compass(),
                here: app.root(),
                back: "api",
                untracked: &[],
                now: Instant::now(),
                said,
            };
            let mut grid = Grid::new(40, 30, Style::default());
            let laid = crate::above::draw(Some(&mut grid), area, (&layer, &shown), look);
            let rows: Vec<Rect> = (laid.spots.into_iter())
                .filter_map(|(rect, hit)| matches!(hit, LayerHit::Attend(_)).then_some(rect))
                .collect();
            (grid.text(), rows)
        };
        let (before, rows_before) = drawn(None);
        assert!(before.contains("Clear finished"), "{before}");
        let (text, rows_after) = drawn(Some(crate::above::ANSWER_UNCONFIRMED));
        assert!(
            text.contains("Unconfirmed: see its tab"),
            "the warning:\n{text}"
        );
        assert_eq!(rows_after, rows_before, "no row moves");
    }

    /// A row's Allow stands only with both its lines in view: in a window cut short under its
    /// first, the request isn't on the screen, so it isn't whole (codex-106 on 6aaa16f3, 1).
    #[test]
    #[cfg(unix)]
    fn a_rows_allow_needs_both_its_lines_in_view() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        let (_dir, mut spaces, index) = acp_asking(COMMAND_PLAN);
        let (_, allow, _) = hovered_ask(&mut spaces, index);
        assert!(
            allow.is_some(),
            "Allow, with room:\n{}",
            screen(&spaces).text()
        );
        let cut = (6..30).rev().find_map(|height| {
            spaces.handle(Event::Resize(100, height));
            let (row, allow, deny) = hovered_ask(&mut spaces, index);
            let grid = screen(&spaces);
            let first = grid.row_text(row.y).contains("Go to Tab");
            let second = grid.row_text(row.y + 1).contains("make clean");
            (first && !second).then_some((allow, deny, grid))
        });
        let (allow, deny, grid) = cut.unwrap_or_else(|| panic!("no height cuts the row"));
        assert!(allow.is_none(), "no Allow:\n{}", grid.text());
        assert!(deny.is_some(), "Deny still:\n{}", grid.text());
    }

    /// While Notifications' own list of workspaces is open over the rows, no row answers, and
    /// a press anywhere but on it only shuts it; shut, the buttons stand their time again
    /// (codex-106 on 6aaa16f3, 4).
    #[test]
    #[cfg(unix)]
    fn a_rows_buttons_stand_down_while_the_list_of_workspaces_is_open() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        let (_dir, mut spaces, index) = acp_asking(COMMAND_PLAN);
        let clock = spaces.app_mut().stop_clock();
        spaces.app_mut().arm_dialogs();
        let (_, allow, _) = hovered_ask(&mut spaces, index);
        let allow = allow.unwrap_or_else(|| panic!("Allow:\n{}", screen(&spaces).text()));
        screen(&spaces);
        spaces.presented();
        clock.advance(std::time::Duration::from_secs(1));
        spaces.layer.as_mut().unwrap().choosing = true;
        screen(&spaces);
        spaces.presented();
        let laid = spaces.lay_out_layer(None);
        let answers = |laid: &crate::above::Laid| {
            (laid.spots.iter()).any(|(_, hit)| matches!(hit, LayerHit::Answer(..)))
        };
        assert!(!answers(&laid), "no Allow or Deny under the list");
        click(&mut spaces, MouseKind::Move, (allow.x + 1, allow.y));
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        spaces.app_mut().poll();
        assert!(
            !spaces.layer.as_ref().unwrap().choosing,
            "the press shut it"
        );
        assert!(
            spaces.app().acp_ask_for_test(index).1,
            "and answered nothing"
        );
        screen(&spaces);
        spaces.presented();
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        spaces.app_mut().poll();
        assert!(
            spaces.app().acp_ask_for_test(index).1,
            "its time starts again"
        );
        assert_eq!(spaces.answer_note, Some(crate::above::JUST_MOVED));
    }

    /// A row of a workspace behind the one in front, answered from the layer too soon: what
    /// came of it shows in the layer the person pressed in, not on the bar of the workspace
    /// that answered, which isn't on the screen (codex-106 on 6aaa16f3, 6).
    #[test]
    #[cfg(unix)]
    fn what_came_of_an_answer_shows_where_it_was_pressed() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        let (dir, mut spaces, _index) = acp_asking(COMMAND_PLAN);
        let api = spaces.space().root().to_path_buf();
        let web = dir.path().join("web");
        fs::create_dir(&web).unwrap();
        let at = spaces.open(web);
        spaces.switch(at);
        assert_ne!(spaces.space().root(), api, "another workspace in front");
        let clock = spaces.app_mut().stop_clock();
        spaces.app_mut().arm_dialogs();
        spaces.show_tab(Tab::Notifications);
        // The row stands, read; then the pointer comes to it, and its buttons are new.
        screen(&spaces);
        spaces.presented();
        clock.advance(std::time::Duration::from_secs(1));
        let laid = spaces.lay_out_layer(None);
        let row = laid.spots.iter().find_map(|(rect, hit)| match hit {
            LayerHit::Attend(row) if row.root == api => Some(*rect),
            _ => None,
        });
        let row = row.unwrap_or_else(|| panic!("api's row:\n{}", screen(&spaces).text()));
        click(&mut spaces, MouseKind::Move, (row.x + 2, row.y));
        let laid = spaces.lay_out_layer(None);
        let allow = laid.spots.iter().find_map(|(rect, hit)| match hit {
            LayerHit::Answer(_, answer) if answer.allow => Some(*rect),
            _ => None,
        });
        let allow = allow.unwrap_or_else(|| panic!("Allow:\n{}", screen(&spaces).text()));
        screen(&spaces);
        spaces.presented();
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        spaces.poll();
        // api answered, too soon for its button: said here, in the layer pressed in.
        assert_eq!(spaces.answer_note, Some(crate::above::JUST_MOVED));
        let grid = screen(&spaces);
        let text = grid.text();
        assert!(
            (text.lines().nth(2)).is_some_and(|l| l.contains("Nothing was done")),
            "on Notifications' title row:\n{}",
            grid.text()
        );
        let at = spaces.find(&api).unwrap();
        let answered = spaces.list[at].space.as_local().unwrap();
        assert_ne!(answered.message_for_test(), crate::above::JUST_MOVED);
    }

    /// Scrolled down so Notifications' title is gone, a row pressed too soon still says what
    /// came of it, on the layer's own row under the tabs; and an answer that couldn't be
    /// confirmed stays said over a refusal after it (codex-106 on e5e830bc, 3).
    #[test]
    #[cfg(unix)]
    fn what_came_of_an_answer_stands_where_nothing_scrolls() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        let (_dir, mut spaces, index) = acp_asking(COMMAND_PLAN);
        let clock = spaces.app_mut().stop_clock();
        spaces.app_mut().arm_dialogs();
        spaces.show_tab(Tab::Notifications);
        spaces.layer.as_mut().unwrap().scroll(2, (100, 10));
        let grid = screen(&spaces);
        assert!(
            !grid.text().contains("[All 1]") && grid.text().contains("what needs you first"),
            "scrolled under the title, which stays:\n{}",
            grid.text()
        );
        spaces.presented();
        clock.advance(std::time::Duration::from_secs(1));
        let (row, allow, _) = hovered_ask(&mut spaces, index);
        let allow = allow.unwrap_or_else(|| panic!("Allow:\n{}", screen(&spaces).text()));
        screen(&spaces);
        spaces.presented();
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        spaces.poll();
        let grid = screen(&spaces);
        let said = (0..grid.height()).find(|&y| (grid.row_text(y)).contains("Nothing was done"));
        let said = said.unwrap_or_else(|| panic!("said in the title:\n{}", grid.text()));
        assert!(
            !grid.text().contains("[All 1]"),
            "still scrolled:\n{}",
            grid.text()
        );
        assert!(
            said < row.y,
            "above the rows, where nothing scrolls:\n{}",
            grid.text()
        );
        spaces.note_answer(crate::above::ANSWER_UNCONFIRMED);
        spaces.note_answer(crate::above::CHANGED);
        assert_eq!(spaces.answer_note, Some(crate::above::ANSWER_UNCONFIRMED));
        spaces.layer = None;
        spaces.poll();
        assert_eq!(spaces.answer_note, None, "gone with the layer");
    }

    /// An ACP agent's edit asks to change a file by a diff, which no row shows: its row on the
    /// layer offers Deny and Go to Tab, never Allow (#172; it offered Go to Tab alone in 0.39.2).
    #[test]
    #[cfg(unix)]
    fn an_acp_edit_row_on_the_layer_offers_deny_and_open_not_allow() {
        let (_dir, mut spaces, index) = acp_asking("{}");
        let (row, allow, deny) = hovered_ask(&mut spaces, index);
        let grid = screen(&spaces);
        assert!(allow.is_none(), "no Allow:\n{}", grid.text());
        assert!(deny.is_some(), "Deny:\n{}", grid.text());
        assert!(
            grid.row_text(row.y).contains("Go to Tab"),
            "{}",
            grid.text()
        );
    }

    /// An ACP agent's command, asked on its row (#172): the request on its second line, and
    /// under the pointer Allow and Deny beside Go to Tab; a press on Allow is taken only once
    /// that button has stood 300 ms in front, however long the row had.
    #[test]
    #[cfg(unix)]
    fn an_acp_command_row_on_the_layer_answers_once_its_button_has_stood() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        let (_dir, mut spaces, index) = acp_asking(COMMAND_PLAN);
        let clock = spaces.app_mut().stop_clock();
        spaces.app_mut().arm_dialogs();
        spaces.show_tab(Tab::Notifications);
        screen(&spaces);
        // The row stands a second before the pointer comes to it.
        clock.advance(std::time::Duration::from_secs(1));
        screen(&spaces);
        let (row, allow, deny) = hovered_ask(&mut spaces, index);
        let grid = screen(&spaces);
        // Presented with input still waiting: it isn't seen yet, however long it stands.
        let frame = spaces.presented_frame();
        spaces.acknowledge(frame);
        clock.advance(std::time::Duration::from_secs(1));
        let line = grid.row_text(row.y);
        assert!(
            line.contains("Go to Tab") && deny.is_some(),
            "{}",
            grid.text()
        );
        assert!(
            grid.row_text(row.y + 1).contains("make clean"),
            "the request, on its second line:\n{}",
            grid.text()
        );
        let allow = allow.unwrap_or_else(|| panic!("Allow:\n{}", grid.text()));
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        spaces.app_mut().poll();
        assert!(
            spaces.app().acp_ask_for_test(index).1,
            "not seen: it still asks"
        );
        // A look finds no input waiting: seen from now.
        spaces.no_input_waiting();
        clock.advance(std::time::Duration::from_millis(299));
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        spaces.app_mut().poll();
        assert!(
            spaces.app().acp_ask_for_test(index).1,
            "too soon: it still asks"
        );
        assert_eq!(spaces.answer_note, Some(crate::above::JUST_MOVED));
        clock.advance(std::time::Duration::from_millis(1));
        click(&mut spaces, MouseKind::Left, (allow.x + 1, allow.y));
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        while spaces.app().acp_ask_for_test(index).1 {
            assert!(Instant::now() < deadline, "Allow answered nothing");
            spaces.app_mut().poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
