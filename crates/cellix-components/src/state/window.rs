//! A state window (#115): drawn from a `Replica` into the window's own grid, in parts laid
//! out by the window. `Chrome` has the tab row and the status row, each `Pane` a document's
//! lines, and `Prediction` the typed edits shown before the server has them. The window
//! routes the person's input to its parts, watches every document a pane shows, and sends
//! what changes the workspace as `Act`s.
//!
//! A surface of its own (a tree, a dialog, the palette) is another part beside these: it
//! takes an area from `layout`, draws there, adds its hits, and says what it watches.

mod agent_context;
mod agents;
mod ask;
mod carets;
mod changes;
mod chrome;
mod clicks;
mod comments;
mod compass;
mod consent;
mod corner;
mod definition;
mod editing;
mod finding;
mod folds;
mod foot;
mod glance;
mod go_to_line;
mod holding;
mod language;
mod launch;
mod line_note;
mod link_menu;
mod looking;
mod maps;
mod moves;
mod names;
mod offers;
mod outline;
mod over;
mod page;
mod page_tools;
mod palette;
mod pane;
mod panes;
mod paste;
mod plan;
mod ports;
mod prediction;
mod preview;
mod problem_list;
mod problems;
mod program;
mod project;
mod question;
mod remote;
mod review;
mod review_discard;
mod review_read;
mod scrollbar;
mod selection_bar;
mod settings;
mod setup;
mod side;
mod side_groups;
mod source;
mod standing;
mod start;
mod start_page;
mod stopped;
mod suggesting;
mod tab_menu;
mod tab_move;
pub mod task;
mod timeline;
mod todos;
mod tree;
mod tree_menu;
mod typing;
mod views;
mod vim;
mod worktree;
mod wrapped;
mod zooming;

use std::collections::HashMap;
use std::ops::Range;

use cellix_render::{Bounds, Grid, Measure, Rect, Rgb, Style};
use cellix_wire::state::{Act, Action, Lines, ObjectId, Refused, Reply, SHELL, Token};
use cellix_wire::{ClientMsg, Input, Key, Mods, MouseKind, Pointer};

pub use chrome::Chrome;
pub use compass::CompassPart;
pub use finding::Finding;
pub use foot::{Foot, FootItem, Spots as FootSpots};
pub use link_menu::LinkPick;
pub use over::Over;
pub use palette::Palette;
pub use pane::{DocView, Pane, Place};
pub use prediction::{Pending, Prediction};
pub use program::{Named, ProgramPart, Said};
pub use question::Asking;
pub use question::WAIT as QUESTION_WAIT;
pub use review::ReviewPart;
pub use settings::SettingsPart;

pub use side::{Side, SideArea};
pub use suggesting::Suggesting;
pub use tree::{Item, Pressed, Tree};

#[derive(Debug)]
struct FileDrag {
    path: String,
    moved: bool,
}

use super::replica::{Applied, Doc, Replica};
use crate::document::Insert;
use crate::look::Look;
use crate::theme::Theme;

/// Shortcuts unavailable on this connection, including F8 with an older
/// server. The App suite also checks the command itself (`Window::command`).
fn not_yet(command: cellix_input::Command) -> Option<&'static str> {
    use cellix_input::Command::*;
    Some(match command {
        NextProblem => "Next Problem",
        PreviousProblem => "Previous Problem",
        SelectNextMatch => "Select the Next Match",
        SelectAllMatches => "Select All Matches",
        AddCursorAbove => "Add Cursor Above",
        AddCursorBelow => "Add Cursor Below",
        _ => return None,
    })
}

/// What a pane says of a file it showed that the server, restarted, has no tab of.
const GONE: &str = "was renamed or deleted while the server restarted";

/// What a kept path names among a new server's tabs.
enum Found {
    One(ObjectId),
    Gone,
    Many,
}

/// The colour a token of code is drawn in (1.31): the theme's, as the frame route's editor
/// maps the highlighter's tokens, and the text's own for one this client doesn't know.
pub fn token_colour(theme: &Theme, token: Token) -> Rgb {
    match token {
        Token::Keyword => theme.keyword,
        Token::String => theme.string,
        Token::Comment => theme.comment,
        Token::Function => theme.function,
        Token::Type => theme.kind,
        Token::Number | Token::Constant => theme.number,
        Token::Attribute | Token::Heading => theme.accent,
        Token::Bracket(depth) => theme.brackets()[usize::from(depth) % 3],
        Token::Stray => theme.error,
        Token::Unknown => theme.text.fg,
    }
}

/// What a press at a place acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A row of the page of a window with nothing open.
    Start(crate::start_page::Do),
    AgentsHeader(crate::agents_page::Press),
    View(usize),
    Setup,
    Tab(ObjectId),
    Close(ObjectId),
    /// A row of the tree, counted from the first shown.
    Entry(usize),
    /// The history under the tree.
    Timeline(crate::timeline::Hit),
    /// A place in a pane's text, by line and column in chars.
    Text {
        pane: usize,
        line: u32,
        column: usize,
    },
    /// A program's tab in the side pane's strip.
    Program(ObjectId),
    StartProgram,
    /// The × of a program's tab.
    CloseProgram(ObjectId),
    /// What starts a program in a group of the side pane, by its number.
    StartIn(usize),
    /// The button that gives a group the whole pane, or gives it back.
    ZoomSplit,
    /// The bar's "Zoom 125%".
    Zoom,
    /// What lists the tabs a group's strip has no room for.
    MoreTabs(usize),
    MaximizeSide,
    /// The button at the far end that hides the side pane, or shows it where it's hidden.
    SideToggle,
    /// The chevron on the tab in front, which lists those its strip has no room for.
    PickTab,
    /// One of the icons at the top right, by its place there.
    Corner(usize),
    Agents,
    AgentsClose,
    Ports,
    PortsClose,
    Problems,
    ProblemsClose,
    /// The Task page's tab among the files', and its ×.
    TaskTab,
    TaskClose,
    Comments,
    CommentsClose,
    Preview(ObjectId),
    PreviewClose(ObjectId),
    /// The line between the editor and the side pane, dragged to size it.
    SideLine,
    /// Compass's button at the status row's right end.
    CompassButton,
    /// The Compass page's tab, and its ×.
    CompassTab,
    CompassClose,
    /// A control on the Compass page, by its place among those it last drew.
    Compass(usize),
    /// The Find bar over the file (1.33).
    Find,
    /// The list of words at the caret (1.33).
    Suggest,
    /// The Settings page, where the files stand (1.37).
    Settings,
    /// An item of the status row (#153).
    Foot(FootItem),
    /// The line on the browser an agent drives, or its action's chip.
    Browsing,
}

/// What the window hands its client.
#[derive(Clone, Debug, PartialEq)]
// A message is most of what goes out and is sent once, so it isn't boxed.
#[allow(clippy::large_enum_variant)]
pub enum Out {
    Send(ClientMsg),
    /// Text for the person's clipboard.
    Clipboard(String),
    /// A picture requested by the person from their comment menu. The
    /// clipboard stays on the client until the exact destination is checked.
    CommentPicture(u64),
}

/// Where each part of the window stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The column the frame starts at, its rail and then the sidebar: the window's first, or
    /// the one after a side pane at the left.
    pub frame: u16,
    /// The Explorer's tree at the left, where the server sends folders and there's room.
    pub tree: Option<Rect>,
    pub tabs: Rect,
    /// One area per pane, side by side.
    pub panes: Vec<Rect>,
    pub status: Rect,
    /// The side pane at the right, while it shows: the editor has what's left of it.
    pub side: Option<SideArea>,
}

/// One window's view of the workspace.
#[derive(Debug)]
pub struct Window {
    pub size: (u16, u16),
    epoch: u64,
    serial: u64,
    last_typed: Option<u64>,
    words: Option<foot::Request>,
    pub chrome: Chrome,
    pub panes: Vec<Pane>,
    /// The side pane's programs this window shows (1.30), each in the area the layout gives
    /// it: the parts draw and take input there, and say through `program_out` what goes.
    pub programs: Vec<ProgramPart>,
    /// The card last drawn over a program that stopped.
    stopped: Option<stopped::Drawn>,
    /// The card where an agent asks to start another, as drawn and as seen.
    consent: consent::Part,
    /// The browser's tab: one that starts again is a program of its own in the same place.
    browser: Option<ObjectId>,
    /// The pane with the keyboard.
    pub focus: usize,
    /// The editor in front has the window, until restored (`panes.rs`).
    editor_maximized: bool,
    pub prediction: Prediction,
    vim: vim::Part,
    page: page::Part,
    selection_bar: selection_bar::Part,
    ask: Option<Box<ask::Question>>,
    /// What was last asked for of each document.
    watched: HashMap<ObjectId, Vec<Lines>>,
    /// Where each press lands, from the last draw.
    hits: Vec<(Rect, Hit)>,
    /// A word for the person on the status row, as a refused action's reason.
    pub said: Option<String>,
    /// The cell the pointer is over, as the last move put it.
    pub hover: Option<(u16, u16)>,
    /// Where in that cell, in columns and rows with their fractions.
    pub pointer: (f32, f32),
    /// The person's theme, which the client sets from its own appearance.
    pub theme: Theme,
    /// A copy waiting for lines of its selection that aren't held yet.
    copying: Option<Copying>,
    pastes: paste::Pastes,
    pub tree: Tree,
    /// Explorer file and whether the pointer has left the tree.
    file_drag: Option<FileDrag>,
    /// A file's tab held by the pointer.
    tab_held: Option<(ObjectId, crate::tab_drag::Held)>,
    readers: preview::Readers,
    drawn_cell: Option<(u32, u32)>,
    /// A success message only after the agent accepted the name.
    file_drop: Option<(u64, String)>,
    /// Whether the server sends the tree's folders (1.16).
    pub tree_on: bool,
    tree_hidden: bool,
    sidebar_drawer: bool,
    pub(super) views_above: bool,
    /// A file the tree asked to open, by the serial of that act and its path: put in front
    /// once the shell lists it.
    opening: Option<(u64, String)>,
    launching: Option<launch::Launch>,
    /// The serial of a close asked for a file with unsaved edits. Till it's answered, which is
    /// with a question, what's typed is for that and not for the file.
    closing: Option<u64>,
    /// The document the server opened for this window's Ctrl+press on a program's output,
    /// and the line, counting from one, to put the caret on: put in front once the shell
    /// lists it (1.33).
    going: Option<(ObjectId, Option<u32>)>,
    /// What's `going` was opened by an agent: the keyboard stays where it is (1.107).
    brought: bool,
    /// It has said how to get back from the side pane to the file.
    explained: bool,
    /// Ctrl or Cmd was held at the last move, so a press opens what the output names there.
    pub opens_links: bool,
    /// The workspace's question, over everything while it's asked.
    pub asking: Asking,
    /// The side pane: whether it shows, how wide, which program is in front, and whether it
    /// has the keyboard, all this window's own.
    pub side: Side,
    /// The command palette, over the window while it's open.
    pub palette: Palette,
    /// The one-line question above the document and its local answer.
    prompt: Option<(go_to_line::Prompt, crate::field::TextBox)>,
    /// What it copied last, to compare a file with where the workspace can't read a clipboard.
    copied: Option<String>,
    /// The act that asked what to offer as a saved review's name.
    naming_review: Option<u64>,
    /// The server is reading or searching a chat's turns for this window: Esc stops it.
    reading_turns: bool,
    page_picker: Option<page_tools::Picker>,
    /// The page the list of the project's pictures was opened for, from its bar.
    picture_for: Option<ObjectId>,
    remote: remote::Part,
    problem: Option<problems::Walk>,
    multiple: Option<carets::Multiple>,
    definition: Option<definition::Jump>,
    language: language::Language,
    project: project::Project,
    task: Option<Box<task::Part>>,
    outline: outline::Panel,
    agent_context: agent_context::Panel,
    maps: maps::Maps,
    timeline: timeline::Timeline,
    /// What there is to offer to install, and the card as drawn.
    offers: offers::Part,
    source: source::Panel,
    todos: todos::Panel,
    /// Compass's page, this window's own tab over the panes while it's open (1.32).
    pub compass: CompassPart,
    /// Find in the file in front, while its bar shows (1.33).
    pub finding: Option<Finding>,
    /// The last press was on the side pane: Ctrl+F looks through the list there.
    pressed_side: bool,
    standing: standing::Standing,
    /// The pane whose scrollbar a press started a drag on, until the button comes up.
    scrolling: Option<usize>,
    wheel: crate::wheel::Wheel,
    input_at: std::time::Instant,
    wheel_at: std::time::Instant,
    /// The last press on a pane's text, which a second and third soon after count on.
    pressed: Option<clicks::Pressed>,
    /// Words that complete the one being typed, while asked for or shown (1.33).
    pub suggesting: Option<Suggesting>,
    /// The Settings page, while it's open in this window (1.37).
    pub settings: Option<SettingsPart>,
    runner: Option<Box<settings::Runner>>,
    worktree: Option<Box<worktree::Draft>>,
    plan: plan::Bar,
    starters: start::Pending,
    agents: agents::Part,
    asking_reviewers: Option<u64>,
    setting_up_reviewers: Option<u64>,
    reviewers: Option<cellix_wire::state::Reviewers>,
    /// A program came to the front, in place of the list it was started from.
    leaving_agents: bool,
    ports: ports::Part,
    problem_list: problem_list::Part,
    comments: comments::Part,
    setup: Option<Box<setup::Part>>,
    opening_setup: Option<(u64, String)>,
    /// Review's page, while the view's Review shows a file (#134).
    pub review: ReviewPart,
    /// What its client tells it of its foot: the bell, and whether it has Quit and a framed
    /// window's items (#153).
    pub foot: Foot,
    /// Where the foot's items stood when it was last drawn.
    foot_spots: FootSpots,
    /// The size of the side pane's programs while no file is in front, in percent.
    program_zoom: u16,
    holding: holding::Holding,
    zoom_spot: zooming::Spot,
    /// The status row's paint in the grid it was last drawn into, which a client raises
    /// with its bar's, as it raises a frame window's (#153).
    foot_paint: (usize, usize),
    /// What its keys do: the view's bindings the shell carries (1.38), over cellix-input's
    /// defaults, as the frame App reads its keys.
    pub bindings: crate::keys::Bindings,
    /// The bindings `bindings` was made from, to make it again only when they change.
    bound: std::collections::BTreeMap<String, Vec<String>>,
    /// The menu a secondary press opened on what a program's output names, while it's open.
    pub menu: Option<crate::menu::Menu<LinkPick>>,

    /// Where it stood on the server before, to stand there again once this one lists its
    /// tabs.
    kept: Option<Kept>,
    /// Input that came while the caret's line was on its way, in order, to take once it's
    /// here: typing there was dropped.
    // The flag follows pasted file names through a wait for the caret line.
    waiting: Vec<(Input, bool)>,
    /// The pane and document the waiting input is for, and the document's name: closed or
    /// gone from that pane before its lines come, what waited is dropped and said, never
    /// put into the file in front after it.
    waiting_for: Option<(usize, ObjectId, String)>,
    /// Documents shown when the server refused lines asked for, as too long to send, with
    /// the watch they were asked by: a line still marked as on its way may be one of them,
    /// so input waiting on one asks again, and is refused again, not left waiting for good.
    refused: Vec<(ObjectId, u32)>,
    /// The input just taken edits where a line isn't held yet.
    blocked: bool,
}

/// The first minor whose server takes `OpenFrom`.
const OPEN_FROM_MINOR: u16 = 33;
/// The first minor whose server takes `AnswerSeen`.
const ANSWER_SEEN_MINOR: u16 = 35;

/// The most input that waits for lines; past it, it's dropped and the window says so.
const WAITING_MOST: usize = 4096;

/// Where a window stood, by path: a new server gives its documents new ids, so this is how a
/// window finds its place again after a restart (`Window::kept`, `Window::resumed`). Within
/// one server's life the paths lead to the same ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    source_draft: String,
    writing: Option<comments::Writing>,
    todo: Option<Box<comments::Linked>>,
    runner: Option<Box<settings::Runner>>,
    worktree: Option<Box<worktree::Draft>>,
    focus: usize,
    panes: Vec<KeptPane>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct KeptPane {
    /// The file in front, by path.
    front: Option<String>,
    /// Where it stood in each file it has shown.
    views: Vec<(String, DocView)>,
}

/// A selection to copy once all its lines are held, if its document hasn't changed by then.
#[derive(Clone, Copy, Debug)]
struct Copying {
    id: ObjectId,
    revision: u64,
    from: Place,
    to: Place,
}

impl Default for Window {
    fn default() -> Self {
        Self::new((80, 24), 0)
    }
}

impl Window {
    pub fn new(size: (u16, u16), epoch: u64) -> Self {
        let mut window = Self {
            size,
            epoch,
            serial: 0,
            last_typed: None,
            words: None,
            chrome: Chrome::default(),
            panes: vec![Pane::default()],
            stopped: None,
            consent: Default::default(),
            browser: None,
            programs: Vec::new(),
            focus: 0,
            editor_maximized: false,
            prediction: Prediction::default(),
            vim: vim::Part::default(),
            page: page::Part::default(),
            selection_bar: selection_bar::Part::default(),
            ask: None,
            watched: HashMap::new(),
            hits: Vec::new(),
            said: None,
            hover: None,
            pointer: (0.0, 0.0),
            theme: Theme::default(),
            copying: None,
            pastes: paste::Pastes::default(),
            tree: Tree::default(),
            file_drag: None,
            tab_held: None,
            readers: Default::default(),
            drawn_cell: None,
            file_drop: None,
            tree_on: false,
            tree_hidden: false,
            sidebar_drawer: false,
            views_above: false,
            opening: None,
            launching: None,
            closing: None,
            explained: false,
            going: None,
            brought: false,
            opens_links: false,
            asking: Asking::default(),
            side: Side::default(),
            palette: Palette::default(),
            prompt: None,
            copied: None,
            naming_review: None,
            reading_turns: false,
            page_picker: None,
            picture_for: None,
            remote: Default::default(),
            problem: None,
            multiple: None,
            definition: None,
            language: Default::default(),
            project: project::Project::default(),
            task: None,
            outline: outline::Panel::default(),
            agent_context: agent_context::Panel::default(),
            maps: maps::Maps::default(),
            timeline: timeline::Timeline::default(),
            offers: Default::default(),
            source: source::Panel::default(),
            todos: todos::Panel::default(),
            compass: CompassPart::default(),
            finding: None,
            pressed_side: false,
            standing: Default::default(),
            scrolling: None,
            wheel: Default::default(),
            input_at: std::time::Instant::now(),
            wheel_at: std::time::Instant::now(),
            pressed: None,
            suggesting: None,
            settings: None,
            runner: None,
            worktree: None,
            plan: Default::default(),
            starters: Default::default(),
            agents: Default::default(),
            asking_reviewers: None,
            setting_up_reviewers: None,
            reviewers: None,
            leaving_agents: false,
            ports: Default::default(),
            problem_list: Default::default(),
            comments: Default::default(),
            setup: None,
            opening_setup: None,
            review: ReviewPart::default(),
            foot: Foot::default(),
            foot_spots: FootSpots::default(),
            program_zoom: crate::zoom::NORMAL,
            holding: holding::Holding::default(),
            zoom_spot: None,
            foot_paint: (0, 0),
            bindings: crate::keys::Bindings::default(),
            bound: std::collections::BTreeMap::new(),
            menu: None,

            kept: None,
            waiting: Vec::new(),
            waiting_for: None,
            refused: Vec::new(),
            blocked: false,
        };
        window.lay_out();
        window
    }

    /// Where it stands now, by path, for a window on the next server.
    pub fn kept(&self, replica: &Replica) -> Kept {
        if let Some(kept) = &self.kept {
            // Its place hasn't been found again yet.
            return kept.clone();
        }
        // A tab with no file has no path to be found by.
        let path = |id: ObjectId| {
            (replica.shell.tabs.iter())
                .find(|t| t.id == id)
                .map(|t| t.path.clone())
                .filter(|path| !path.is_empty())
        };
        let panes = (self.panes.iter())
            .map(|pane| {
                // Select All is of one server's revision, which the next doesn't count by.
                let view_of = |view: DocView| DocView {
                    whole: None,
                    ..view
                };
                let mut views: Vec<(String, DocView)> = (pane.views())
                    .filter_map(|(id, view)| Some((path(id)?, view_of(view))))
                    .collect();
                let front = match (pane.doc, &pane.gone) {
                    (Some(id), _) => path(id),
                    (None, Some((path, view))) => {
                        views.push((path.clone(), view_of(*view)));
                        Some(path.clone())
                    }
                    (None, None) => None,
                };
                KeptPane { front, views }
            })
            .collect();
        Kept {
            source_draft: self.source.view.message.text().into(),
            worktree: self.worktree.clone().map(|mut draft| {
                draft.disconnect();
                draft
            }),
            runner: self
                .runner
                .as_deref()
                .cloned()
                .map(|r| Box::new(r.disconnected())),
            todo: self
                .comments
                .todo
                .as_deref()
                .cloned()
                .map(|t| Box::new(t.disconnected())),
            writing: self
                .comments
                .writing
                .clone()
                .map(comments::Writing::disconnected),
            focus: self.focus,
            panes,
        }
    }

    /// A window on a new server that stands where `kept` stood, once the server lists its
    /// tabs.
    pub fn resumed(size: (u16, u16), epoch: u64, kept: Kept) -> Self {
        let mut window = Self::new(size, epoch);
        window.panes = (0..kept.panes.len().max(1))
            .map(|_| Pane::default())
            .collect();
        window.focus = kept.focus.min(window.panes.len() - 1);
        window.runner = kept.runner.clone();
        window.source.view.message.set(kept.source_draft.clone());
        window.worktree = kept.worktree.clone();
        if let Some(todo) = kept.todo.clone() {
            window.side.show(side::Panel::Comments, true);
            window.comments.todo = Some(todo);
        }
        if let Some(writing) = kept.writing.clone() {
            window.side.show(side::Panel::Comments, true);
            window.comments.writing = Some(writing);
            window.comments.reveal = true;
        }
        window.kept = Some(kept);
        window.lay_out();
        window
    }

    /// Finds the kept place among the tabs the server lists: each pane's file in front and
    /// where it stood in each. A file no tab has now was renamed or deleted, which its pane
    /// says until that path comes back or another tab is picked there.
    fn resume(&mut self, replica: &Replica) {
        let found = |path: &str| {
            let mut tabs =
                (replica.shell.tabs.iter()).filter(|t| !path.is_empty() && t.path == path);
            match (tabs.next(), tabs.next()) {
                (Some(tab), None) => Found::One(tab.id),
                (None, _) => Found::Gone,
                (Some(_), Some(_)) => Found::Many,
            }
        };
        // Only a path that names one tab is stood on: two of it would be a guess.
        let id_of = |path: &str| match found(path) {
            Found::One(id) => Some(id),
            _ => None,
        };
        if let Some(kept) = self.kept.take() {
            for (pane, kept) in self.panes.iter_mut().zip(kept.panes) {
                for (path, view) in &kept.views {
                    if let Some(id) = id_of(path) {
                        pane.set_view(id, *view);
                    }
                }
                let Some(front) = kept.front else {
                    continue;
                };
                match found(&front) {
                    Found::One(id) => pane.doc = Some(id),
                    // Which of them was it isn't known: the server's own front is shown.
                    Found::Many => {}
                    Found::Gone => {
                        let view = (kept.views.iter())
                            .find(|(path, _)| *path == front)
                            .map_or_else(DocView::default, |(_, view)| *view);
                        pane.doc = None;
                        pane.gone = Some((front, view));
                    }
                }
            }
        }
        let mut gone = Vec::new();
        for pane in &mut self.panes {
            let Some((path, view)) = pane.gone.clone() else {
                continue;
            };
            match id_of(&path) {
                Some(id) if pane.doc.is_none() => {
                    pane.set_view(id, view);
                    pane.doc = Some(id);
                    pane.gone = None;
                }
                _ => gone.push(path),
            }
        }
        if !gone.is_empty() {
            self.said = Some(format!("{} {}", gone.join(", "), GONE));
        } else if self.said.as_ref().is_some_and(|said| said.ends_with(GONE)) {
            // What was gone is back.
            self.said = None;
        }
    }

    /// The document in the pane with the keyboard.
    pub fn active(&self) -> Option<ObjectId> {
        self.panes.get(self.focus).and_then(|p| p.doc)
    }

    /// The person puts a tab in front: a file still opening, or one a program's output named,
    /// doesn't take its place when the server lists it later.
    fn pick(&mut self, id: Option<ObjectId>) {
        self.clear_carets();
        self.opening = None;
        self.going = None;
        if id.is_some() {
            self.task_behind();
        }
        self.set_active(id);
    }

    fn set_active(&mut self, id: Option<ObjectId>) {
        if let Some(pane) = self.panes.get_mut(self.focus) {
            if id.is_some() {
                pane.gone = None;
            }
            pane.doc = id;
        }
    }

    /// Unconfirmed edits.
    pub fn pending(&self) -> usize {
        self.prediction.len()
    }

    fn compact(&self) -> bool {
        self.size.0 < crate::tree::COMPACT_WIDTH
            || (matches!(
                self.over(),
                Some(Over::Setup | Over::Review | Over::Compass | Over::Settings)
            ) && self.size.0 < crate::tree::PAGE_COMPACT_WIDTH)
    }

    /// Whether the side pane takes the editor's whole room without being maximized, so what
    /// opens there needs the keyboard to be seen.
    fn side_covers(&self) -> bool {
        self.side.covers(self.size, self.side_left(), false)
    }

    /// Brings a view up in the side pane, from behind a drawer over a narrow window.
    fn show_panel(&mut self, panel: side::Panel) {
        self.drawer_away();
        let covers = self.side_covers();
        self.side.come_out();
        self.side.show(panel, covers);
    }

    /// Puts away a drawer that stands over the whole of a narrow window.
    fn drawer_away(&mut self) {
        if self.compact() && self.tree_width() > 0 {
            self.sidebar_drawer = false;
            self.tree_hidden = true;
        }
    }

    /// Whether its cards are short: in a window about as narrow as Claude Code leaves, or
    /// under the file.
    fn short_cards(&self) -> bool {
        self.size.0 < crate::page_menu::DOCK_WIDTH
            || self.layout().side.is_some_and(|side| side.under)
    }

    /// The columns left of the side pane. A drawer in a crowded window stands over the file
    /// and not the pane, which keeps its place as one comes and goes.
    fn side_left(&self) -> u16 {
        let sidebar = if self.needs_drawer() && !self.compact() {
            0
        } else {
            self.tree_width()
        };
        if sidebar > 0 {
            sidebar
        } else {
            self.rail_alone()
        }
    }

    /// For a press on a file's text with nothing over it: where the keyboard's pane and its
    /// caret are, and whether the side pane shows.
    fn press_on_file(&self, replica: &Replica, input: &Input) -> Option<((usize, Place), bool)> {
        let Input::Mouse { kind, x, y, .. } = input else {
            return None;
        };
        let clear = *kind == MouseKind::Left
            && self.over().is_none()
            && self.menu.is_none()
            && !self.palette.is_open()
            && self.prompt.is_none()
            && self.ask.is_none()
            && self.comments.writing.is_none()
            && question::asked(replica).is_none();
        let layout = self.layout();
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        let on_file = (layout.panes.iter()).any(|pane| pane.contains(at.0, at.1));
        (clear && on_file).then(|| {
            let caret = self.panes[self.focus].view().caret;
            ((self.focus, caret), layout.side.is_some())
        })
    }

    /// Before a sidebar view's own command: over a page such as Review, a window with no room
    /// beside it shows the sidebar as a drawer. What isn't in view counts as hidden, so the
    /// first press shows it.
    fn drawer_over_page(&mut self) {
        if self.over().is_some() && self.needs_drawer() && self.layout().tree.is_none() {
            self.tree_hidden = true;
            self.sidebar_drawer = true;
        }
    }

    fn needs_drawer(&self) -> bool {
        self.compact() || self.side.crowded(self.size.0)
    }

    /// The tree's columns: a quarter of the window within the sidebar's bounds, as a frame
    /// window's, and none in a window too narrow for one beside the file.
    fn tree_width(&self) -> u16 {
        if self.sidebar_drawer && self.needs_drawer() && !self.tree_hidden {
            return crate::tree::WIDTH.min(self.size.0.saturating_sub(1));
        }
        let w = self.size.0;
        let rail = self.rail_width();
        let drawer = ((self.todos.shown
            || self.outline.shown
            || self.agent_context.shown
            || self.source.shown
            || self.compass.sidebar)
            && !self.tree_hidden)
            || self.project.focused();
        if drawer && self.over().is_none() {
            // As wide as the tree would be, but whole where it's a drawer over the file.
            let width = if self.compact() {
                crate::tree::WIDTH
            } else {
                (w / 4).clamp(crate::tree::LEAST_WIDTH, crate::tree::WIDTH)
            }
            .min(w.saturating_sub(1));
            return width + rail;
        }
        if !self.tree_on || self.tree_hidden || self.needs_drawer() {
            return 0;
        }
        (w / 4).clamp(crate::tree::LEAST_WIDTH, crate::tree::WIDTH) + rail
    }

    /// The parts' areas: the tree at the left above the status row, the tab row on top of
    /// the rest, the status row at the foot, and the panes side by side between them.
    pub fn layout(&self) -> Layout {
        let (w, h) = self.size;
        if self.agents_layout() {
            let side = self.agents_area();
            let none = Rect::new(side.tabs.x, 0, 0, 1);
            return Layout {
                frame: 0,
                tree: None,
                tabs: none,
                panes: vec![none; self.panes.len()],
                status: Rect::new(0, h.saturating_sub(1), w, 1),
                side: Some(self.side.grouped(side)),
            };
        }
        let full = self.side.maximized && self.side.open && self.side.focused;
        let alone = self.editor_maximized && !full;
        let sidebar = if full || alone { 0 } else { self.tree_width() };
        // The views' own columns stay with the sidebar away, as on frames, to bring it back.
        let first = if sidebar > 0 {
            sidebar
        } else {
            self.rail_alone()
        };
        // The side pane takes its room off the right first, or off the foot; the editor has
        // what's left. A drawer over a narrow window stands over it, unless it has the keys.
        let hidden = alone || self.compact() && sidebar > 0 && !self.side.focused;
        let beside = if full { first } else { self.side_left() };
        let side = (!hidden)
            .then(|| self.side.area(self.size, beside, full))
            .flatten()
            .map(|area| self.side.grouped(area));
        let under = side.filter(|s| s.under);
        // At the left the pane comes first, then the frame, then the file to the window's
        // right, with a column of the frame between the two sheets where nothing else is.
        let at_left = side.filter(|s| s.left);
        let frame = at_left.map_or(0, |s| s.tabs.right());
        let left = frame + first + u16::from(at_left.is_some() && first == 0);
        let right = (side.filter(|s| !s.under && !s.left))
            .map_or(w, |s| s.divider.x)
            .max(left);
        // The row the editor's part ends at.
        let foot = under.map_or(h.saturating_sub(1), |s| s.divider.y);
        let width = right.saturating_sub(left);
        let strip = self.strip_row();
        let body = Rect::new(
            left,
            1 + strip,
            width,
            foot.saturating_sub(1 + strip + self.plan_rows(width)),
        );
        let panes = self.pane_areas(body);
        Layout {
            frame,
            tree: (sidebar > 0).then(|| {
                // A pane under the file starts where the sidebar ends, so that runs to the foot.
                let foot = if self.compact() {
                    foot
                } else {
                    h.saturating_sub(1)
                };
                let body = self.sidebar_body(sidebar, foot);
                Rect::new(frame + body.x, body.y, body.w, body.h)
            }),
            tabs: Rect::new(left, 0, right.saturating_sub(left), 1),
            panes,
            status: Rect::new(0, h.saturating_sub(1), w, 1),
            side,
        }
    }

    fn lay_out(&mut self) {
        self.take_sidebar_back();
        let layout = self.layout();
        for (pane, area) in self.panes.iter_mut().zip(layout.panes) {
            pane.set_area(area);
        }
    }

    /// The window's new size: each pane whose caret was in view keeps it in view, and asks
    /// for the lines it now wants.
    pub fn resize(&mut self, replica: &mut Replica, size: (u16, u16)) -> Vec<Out> {
        self.lay_out();
        if self.size != size {
            self.page.drawn.clear();
            self.readers.unseen();
            self.source.unseen();
            self.let_go_of_drags();
            self.comments.emoji = None;
            self.close_machines();
            self.plan.unseen();
        }
        let shown: Vec<bool> = (self.panes.iter()).map(Pane::caret_row_visible).collect();
        self.size = size;
        // The sidebar beside a wide page is no longer an open drawer.
        // Narrowing the window again must wait for another press.
        if !self.needs_drawer() {
            self.sidebar_drawer = false;
        }
        self.lay_out();
        for (pane, shown) in self.panes.iter_mut().zip(shown) {
            if shown {
                pane.show_caret();
            }
        }
        self.clamp(replica);
        self.watch(replica)
    }

    /// Takes in what a batch changed, and says what to ask for.
    pub fn applied(&mut self, replica: &mut Replica, applied: &Applied) -> Vec<Out> {
        // The tabs as they were went with the batch: only the file in front counts here.
        let before = self.active();
        let out = self.take_applied(replica, applied);
        if self.side.maximized && self.active() != before && self.active().is_some() {
            self.side.maximized = false;
            self.lay_out();
        }
        out
    }

    fn take_applied(&mut self, replica: &mut Replica, applied: &Applied) -> Vec<Out> {
        self.take_answers(replica, applied);
        if applied.snapshot {
            self.selection_bar = Default::default();
        }
        if question::asked(replica).is_some() {
            self.page.confirm = None;
        }
        self.take_figures(applied);
        if applied.snapshot {
            self.readers.reset();
        }
        self.vim_applied(replica, applied);
        if let Some(writing) = self.comments.writing.as_mut() {
            let detached = writing.detached();
            writing.follow_source(replica, self.comments.draft_number);
            if !detached && writing.detached() {
                self.comments.reveal = true;
            }
        }
        self.tree_on = replica.kinds.iter().any(|kind| kind == "Folder");
        self.take_machines(replica, applied);
        if applied.shell {
            // One back after the server restarted keeps the keyboard where it was.
            let back = self.kept.is_some();
            self.vim_setting(replica);
            self.plan.take(replica.shell.plan.as_deref(), replica.minor);
            let open: Vec<ObjectId> = replica.shell.tabs.iter().map(|t| t.id).collect();
            self.close_panes(&open);
            for (i, pane) in self.panes.iter_mut().enumerate() {
                pane.keep(&open);
                if i != self.focus && pane.doc.is_some_and(|id| !open.contains(&id)) {
                    pane.doc = None;
                }
            }
            let shown = self.chrome.take_shell(replica, self.active());
            // A pane saying its file is gone keeps saying so until it comes back.
            if self.panes.get(self.focus).is_none_or(|p| p.gone.is_none()) {
                self.set_active(shown);
            }
            if let Some((_, path)) = &self.opening
                && let Some(tab) = replica.shell.tabs.iter().find(|t| &t.path == path)
            {
                self.set_active(Some(tab.id));
                self.opening = None;
                self.task_behind();
            }
            self.resume(replica);
            if self.bound != replica.shell.keybindings {
                self.bound = replica.shell.keybindings.clone();
                let set = (self.bound.iter())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                self.bindings = crate::keys::Bindings::new(&set);
                self.palette.keybindings = set;
                self.selection_bar.comment_label = None;
                self.selection_bar.ask_label = None;
            }
            let browser = (replica.shell.programs.iter()).find(|p| p.browser);
            let browser = browser.map(|p| p.id);
            let arriving = !self.side.listed && !back;
            if let (Some(old), Some(new)) = (self.browser, browser) {
                self.side.replaced(old, new);
            }
            self.browser = browser;
            self.side.on_left = replica.shell.pane_left;
            self.side.take_programs(
                &replica.shell.programs,
                applied.snapshot
                    && replica.minor >= cellix_wire::state::ACP_CONVERSATION_SINCE
                    && replica.shell.tabs.is_empty(),
            );
            if arriving {
                // The review exercise comes with its comment in view, as on frames.
                if replica.shell.opens_comments && self.side.active.is_none() {
                    self.side.show(side::Panel::Comments, false);
                }
                self.side.place_keys(&replica.shell.programs);
            }
            self.take_layouts(replica);
            self.side.regroup(&replica.shell.programs);
            self.side.layouts.answered(replica.through);
            self.take_image(replica);
            let programs = &replica.shell.programs;
            self.programs
                .retain(|p| programs.iter().any(|t| t.id == p.id));
            for tab in programs {
                if !self.programs.iter().any(|p| p.id == tab.id) {
                    let mut part = ProgramPart::new(tab.id);
                    part.conversation.markdown = self.comments.markdown;
                    self.programs.push(part);
                }
            }
        }
        if let Some(opened) = applied.opened.or(applied.brought) {
            self.going = Some(opened);
            self.brought = applied.opened.is_none();
        }
        if applied.settings {
            self.take_settings(replica);
        }
        if let Some(serial) = self.setting_up_reviewers
            && (applied.snapshot || replica.through >= serial)
        {
            self.setting_up_reviewers = None;
            if !applied.snapshot
                && applied.settings
                && let Some(area) = self.settings_area()
                && let Some(part) = &mut self.settings
                && part.page.section == crate::settings_page::Section::Integrations
            {
                part.page.show_agents(area);
            }
        }
        if applied.comments {
            self.comment_notice(replica, applied.snapshot);
        }
        self.take_setup(replica, applied.setup);
        let withdrawn = self.take_review(replica, applied);
        self.take_worktree(applied);
        if applied.snapshot {
            self.last_typed = None;
            self.words = None;
        }
        if let Some(words) = applied.words
            && let Some(request) = &mut self.words
            && request.serial == words.serial
        {
            request.answer = Some(words);
        }
        if applied.snapshot || self.over() != Some(Over::Review) {
            self.reviewers = None;
            if matches!(
                self.menu.as_ref().and_then(|m| m.action(0)),
                Some(LinkPick::Reviewer(_))
            ) {
                self.menu = None;
            }
        }
        if let Some(serial) = self.asking_reviewers {
            if applied.snapshot {
                self.asking_reviewers = None;
            } else if let Some(menu) = &applied.reviewers
                && menu.serial == serial
            {
                self.reviewers = Some(menu.clone());
                self.asking_reviewers = None;
            } else if replica.through >= serial {
                self.asking_reviewers = None;
            }
        }
        self.take_starters(replica, applied);
        self.take_offer(replica, applied);
        self.take_turns(applied);
        self.take_synctex(replica, applied);
        self.take_maps(applied);
        self.take_timeline(applied);
        self.take_offers(replica, applied);
        self.outline.take(applied);
        self.agent_context.take(applied);
        self.take_source(replica, applied);
        self.todos.take(applied);
        self.take_todo_dialog(applied);
        self.take_picker_list(replica, applied);
        let picked = self.take_quick(replica, applied);
        self.take_folders(replica, applied);
        self.go(replica);
        // Both in one batch, as the file a window starts on and one opened from a shell right
        // after: the server names the one from outside last, and it's followed last.
        if applied.opened.is_some() && applied.brought.is_some() {
            self.going = applied.brought;
            self.brought = true;
            self.go(replica);
        }
        self.found(replica, applied);
        self.suggested(replica, applied);
        self.problem_arrived(replica, applied);
        self.take_carets(replica, applied);
        if let Some(files) = &applied.picture_files {
            self.palette.pictures(files);
        }
        for id in &applied.dropped {
            self.watched.remove(id);
        }
        self.clamp(replica);
        let mut out: Vec<Out> = self.copied(replica).into_iter().collect();
        out.extend(withdrawn);
        out.extend(picked);
        out.extend(self.take_task(replica, applied));
        if applied.brought.is_some() {
            // Out from behind a page, as on frames. The server settles whether Review goes: a
            // proposal an agent waits on stays.
            out.extend(match self.over() {
                Some(Over::Compass) => self.close_compass(replica),
                Some(Over::Setup) => self.close_setup(replica),
                Some(Over::Settings) => self.close_settings(replica),
                Some(Over::Review | Over::Task) | None => Vec::new(),
            });
        }
        // What a program copied after this window's key or press (1.30).
        for (_, text) in &applied.copies {
            self.vim.register.clone_from(text);
            out.push(Out::Clipboard(text.clone()));
        }
        if applied.shell {
            out.extend(self.take_remote(replica, applied.snapshot));
        }
        out.extend(self.follow_definition(replica, applied));
        self.take_language(replica, applied);
        out.extend(self.take_project(replica, applied));
        if applied.snapshot {
            self.comments.target = None;
        }
        self.follow_comment(replica);
        self.vim_target();
        out.extend(self.vim_history(replica));
        out.extend(self.replay(replica));
        out.extend(self.continue_setup(replica));
        out.extend(self.finish_launch(replica, applied));
        if applied.compass {
            self.compass.received(replica, applied.snapshot);
            if replica.compass.is_none() {
                self.compass.page = None;
            }
            out.extend(self.compass_wants(replica));
        }
        self.clamp(replica);
        out.extend(self.watch(replica));
        out
    }

    /// The waiting copy, once all its lines came; nothing, and a word, if the text changed
    /// first.
    fn copied(&mut self, replica: &Replica) -> Option<Out> {
        let copying = self.copying?;
        let doc = self.shown(replica, copying.id)?;
        if doc.head.revision != copying.revision {
            self.done_copying();
            self.said = Some("The text changed before it was copied: copy it again".into());
            return None;
        }
        let text = Self::text_of(&doc, copying.from, copying.to)?;
        self.done_copying();
        self.vim.register.clone_from(&text);
        self.palette.copied_line = text
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .into();
        Some(Out::Clipboard(text))
    }

    /// Lets go of a copy that waited for lines, and of the lines it asked for: what's
    /// watched of its document is asked for again as the panes want it, so the window
    /// doesn't stay pinned to the whole selection.
    fn done_copying(&mut self) {
        if let Some(copying) = self.copying.take() {
            self.watched.remove(&copying.id);
        }
    }

    /// The text between two places, if every line of it is held.
    fn text_of(doc: &Doc, from: Place, to: Place) -> Option<String> {
        doc.text(doc.byte_at(from.0, from.1)?, doc.byte_at(to.0, to.1)?)
    }

    /// Asks for what the panes lack of the documents they show, and lets go of the others.
    pub fn watch(&mut self, replica: &mut Replica) -> Vec<Out> {
        self.mark_carets(replica);
        self.lay_out();
        self.preview_quick(replica);
        self.finish_quick_jump(replica);
        let mut out = Vec::new();
        if self.review.id.is_some()
            && let Some(page) = self.review.over.take()
            && self.over() == Some(page)
        {
            out.extend(self.leave_page(replica));
        }
        out.extend(self.watch_source(replica));
        out.extend(self.watch_outline(replica));
        out.extend(self.watch_agent_context(replica));
        out.extend(self.watch_todos(replica));
        if self.layout().tree.is_some()
            && !self.project.shown
            && !self.todos.shown
            && !self.outline.shown
            && !self.agent_context.shown
            && !self.compass.sidebar
            && !self.source.shown
        {
            self.tree.forget_gone(replica);
            let folders = self.tree.watch(replica);
            out.extend(folders.into_iter().map(|w| Out::Send(ClientMsg::Watch(w))));
        }
        out.extend(self.watch_previews(replica));
        // Each shown document, with every pane's wanted and comfortable lines.
        let mut shown: Vec<(ObjectId, Vec<(Lines, Lines)>)> = Vec::new();
        self.forget_pages(replica);
        let whole: Vec<Option<Lines>> = (self.panes.iter())
            .map(|pane| self.page_lines(replica, pane.doc?))
            .collect();
        for (i, pane) in self.panes.iter_mut().enumerate() {
            let Some(id) = pane.doc else {
                continue;
            };
            if replica
                .shell
                .tabs
                .iter()
                .any(|t| t.id == id && t.preview.is_some())
            {
                continue;
            }
            // Not known yet, its lines are asked for where the pane stands, which is a kept
            // place after a restart.
            let range = match (replica.doc(id), whole[i]) {
                (_, Some(lines)) => (lines, lines),
                (Some(doc), None) if doc.known => {
                    pane.pace(doc, self.watched.get(&id).map(Vec::as_slice))
                }
                _ => pane.wanted(pane.view().top.saturating_add(2 * pane.rows())),
            };
            // A page's are its lines, and a pane's its rows, which leave out what's folded.
            let mut want = match whole[i] {
                Some(_) => vec![range],
                None => {
                    let (wanted, comfortable) = range;
                    let none = Lines::new(0, 0);
                    let lines = |rows| pane.hidden().lines(rows).into_iter();
                    (lines(wanted).map(|l| (l, none)))
                        .chain(lines(comfortable).map(|l| (none, l)))
                        .collect()
                }
            };
            // The headers over its top, which may be far above it.
            want.extend(pane.pins().iter().map(|line| {
                let line = Lines::new(*line, line + 1);
                (line, line)
            }));
            // The caret's line, where typing goes, though scrolled away from it, and the
            // selection's other end, which typing over it needs as much. With the line
            // either side: a move up or down measures it, and the empty line after a last
            // line end is known only from the line before it, since no chunk holds it.
            if i == self.focus {
                let view = pane.view();
                for line in std::iter::once(view.caret.0).chain(view.anchor.map(|a| a.0)) {
                    let end = Lines::new(line.saturating_sub(1), line.saturating_add(2));
                    want.push((end, end));
                }
                if let Some(doc) = replica.doc(id).filter(|_| !pane.hidden().is_empty()) {
                    let (above, below) = pane.beside(doc, view.caret.0);
                    for line in [above, below] {
                        let line = Lines::new(line, line + 1);
                        want.push((line, line));
                    }
                }
            }
            match shown.iter_mut().find(|(d, _)| *d == id) {
                Some((_, wants)) => wants.extend(want),
                None => shown.push((id, want)),
            }
        }
        if let Some((id, lines)) = self.comments.want
            && let Some((_, wants)) = shown.iter_mut().find(|(d, _)| *d == id)
        {
            wants.push((lines, lines));
        }
        if let Some((id, lines, _)) = self.vim.pin
            && let Some((_, wants)) = shown.iter_mut().find(|(d, _)| *d == id)
        {
            wants.push((lines, lines));
        }
        if let Some((id, lines)) = self.vim.need
            && let Some((_, wants)) = shown.iter_mut().find(|(d, _)| *d == id)
        {
            wants.push((lines, lines));
        }
        // A waiting copy wants all its lines.
        if let Some(copying) = self.copying
            && let Some((_, wants)) = shown.iter_mut().find(|(d, _)| *d == copying.id)
        {
            let lines = Lines::new(copying.from.0, copying.to.0 + 1);
            wants.push((lines, lines));
        }
        let stale: Vec<ObjectId> = (self.watched.keys())
            .filter(|id| !shown.iter().any(|(d, _)| d == *id))
            .copied()
            .collect();
        for id in stale {
            self.watched.remove(&id);
            out.push(Out::Send(ClientMsg::Watch(replica.unwatch(id))));
        }
        for (id, wants) in shown {
            // Keep the last request while it covers every pane's view and
            // that pane's reserve for the next round trip.
            let asked = self.watched.get(&id).is_some_and(|ranges| {
                let mut wants = wants.iter().filter(|(_, c)| c.start < c.end);
                wants.all(|(_, comfortable)| {
                    ranges
                        .iter()
                        .any(|r| r.start <= comfortable.start && comfortable.end <= r.end)
                })
            });
            if asked {
                continue;
            }
            let wanted = wants.into_iter().map(|(wanted, _)| wanted);
            let ranges = merged(wanted.filter(|w| w.start < w.end).collect());
            self.watched.insert(id, ranges.clone());
            out.push(Out::Send(ClientMsg::Watch(replica.watch(id, ranges))));
        }
        out.extend(self.watch_maps(replica));
        out.extend(self.watch_timeline(replica));
        out.extend(self.watch_programs(replica));
        out.extend(self.say_standing(replica));
        out.extend(self.watch_comment_pictures(replica));
        out.extend(self.watch_review(replica));
        // A page that took the file's place closes the list at its caret, and what the
        // server still answers for it finds none.
        if self.over().is_some() {
            self.suggesting = None;
        }
        // After the watches, so the server has the file when its search comes.
        out.extend(self.follow_find(replica));
        out.extend(self.watch_words(replica));
        out.extend(self.watch_quick(replica));
        out.extend(self.watch_folders(replica));
        out
    }

    /// Each program in view in the side pane is watched and sized to its area; the others are
    /// let go of.
    fn watch_programs(&mut self, replica: &mut Replica) -> Vec<Out> {
        let programs = &replica.shell.programs;
        self.side.remember(programs);
        let shown = (self.layout().side)
            .map(|area| self.side.in_view(area, programs))
            .unwrap_or_default();
        // Each in its own cells.
        let shown: Vec<_> = (shown.into_iter())
            .map(|(id, body)| (id, self.program_cells(replica, id, body)))
            .collect();
        // One behind another keeps its size with the pane, as on frames: it's drawn for it when
        // it comes to the front.
        let area = self.layout().side;
        let behind: Vec<_> = (self.programs.iter().map(|part| part.id))
            .filter(|id| !shown.iter().any(|(s, _)| s == id))
            .filter_map(|id| Some((id, self.side.body_of(id, area?)?)))
            .map(|(id, body)| (id, self.program_cells(replica, id, body)))
            .collect();
        let (mut out, mut sized) = (Vec::new(), Vec::new());
        if std::mem::take(&mut self.leaving_agents) {
            out.extend(self.close_agents(replica));
        }
        for part in &mut self.programs {
            let body = shown.iter().find(|(id, _)| *id == part.id);
            match body.map(|(_, body)| *body) {
                Some(body) => {
                    sized.extend(part.resize(body).map(|action| (part.id, action)));
                    out.extend(
                        part.watch(replica, body)
                            .map(|w| Out::Send(ClientMsg::Watch(w))),
                    );
                    if let Some(text) = part.late_copy(replica) {
                        self.said = Some("Copied".into());
                        out.push(Out::Clipboard(text));
                    }
                }
                None => {
                    if let Some((_, body)) = behind.iter().find(|(id, _)| *id == part.id) {
                        sized.extend(part.resize(*body).map(|action| (part.id, action)));
                    }
                    out.extend(
                        part.unwatch(replica)
                            .map(|w| Out::Send(ClientMsg::Watch(w))),
                    );
                }
            }
        }
        for (id, action) in sized {
            out.extend(self.program_out(id, vec![Said::Act(action)]));
        }
        out
    }

    /// An answer the delta didn't carry: a refused edit stops prediction and says why.
    pub fn reply(&mut self, replica: &Replica, reply: &Reply) {
        if !matches!(reply.outcome, cellix_wire::state::Outcome::Done)
            && self.language.refused(reply.serial)
        {
            return;
        }
        self.ask_reply(reply);
        if self
            .file_drop
            .as_ref()
            .is_some_and(|(serial, _)| *serial == reply.serial)
            && let Some((_, words)) = self.file_drop.take()
            && matches!(reply.outcome, cellix_wire::state::Outcome::Done)
        {
            self.said = Some(words);
        }
        self.remote.refused(reply.serial);
        self.folders_reply(reply.serial);
        if !matches!(reply.outcome, cellix_wire::state::Outcome::Done) {
            self.quick_refused(reply.serial);
            if self.asking_reviewers == Some(reply.serial) {
                self.asking_reviewers = None;
            }
            if self.setting_up_reviewers == Some(reply.serial) {
                self.setting_up_reviewers = None;
            }
        }
        if self.worktree_reply(reply) || self.runner_reply(reply) {
            // The form already shows any refusal beside its fields.
            return;
        }
        self.todo_reply(reply);
        self.comment_reply(reply);
        self.line_note_reply(reply);
        self.compass.reply(reply);
        self.launch_reply(reply);
        self.layout_reply(reply);
        if self
            .definition
            .as_ref()
            .is_some_and(|j| j.serial == reply.serial)
        {
            self.definition = None;
        }
        self.project.refused(reply.serial);
        if self
            .multiple
            .as_ref()
            .is_some_and(|m| m.serial == reply.serial)
        {
            self.clear_carets();
            let pane = &mut self.panes[self.focus];
            pane.place(pane.view().caret, false);
        }
        if self.prediction.reply(reply) {
            // That a change is proposed, told late, doesn't take the place of why a press on
            // it did nothing: its page says as much.
            let late = reply.correction.as_deref() == Some(crate::foot::PROPOSING)
                && self.said.as_deref().is_some_and(review_read::refusal);
            if !late {
                self.said = reply.correction.clone();
            }
            if self
                .opening
                .as_ref()
                .is_some_and(|(serial, _)| *serial == reply.serial)
            {
                self.opening = None;
            }
            // Not of an action: lines asked for that the server won't send. What waited
            // for them would wait for good.
            if reply.serial == 0 {
                match &reply.refused {
                    Some(refused) => self.refused_lines(replica, refused),
                    None => self.refused_anything(replica),
                }
            }
        }
    }

    /// Lines of one document refused, under the watch they were asked with: only what waited
    /// for those lines there is dropped. One under another watch is of lines since asked
    /// for again.
    fn refused_lines(&mut self, replica: &Replica, refused: &Refused) {
        let id = refused.id;
        if replica
            .doc(id)
            .is_none_or(|d| d.generation != refused.generation)
        {
            return;
        }
        if !self.refused.contains(&(id, refused.generation)) {
            self.refused.push((id, refused.generation));
        }
        let meets = |from: u32, to: u32| refused.lines.start <= to && from < refused.lines.end;
        // What waits, waits in the focused pane for its selection's ends and the line either
        // side, as watched.
        let view = self.panes[self.focus].view();
        let waits_there = (self.waiting_for.as_ref()).is_some_and(|(_, on, _)| *on == id)
            && std::iter::once(view.caret.0)
                .chain(view.anchor.map(|a| a.0))
                .any(|line| meets(line.saturating_sub(1), line.saturating_add(1)));
        if waits_there
            || self
                .vim
                .need
                .is_some_and(|(on, lines)| on == id && meets(lines.start, lines.end - 1))
        {
            self.cancel_vim_wait();
        }
        if (self.copying).is_some_and(|c| c.id == id && meets(c.from.0, c.to.0)) {
            self.done_copying();
        }
    }

    /// A refusal that doesn't say what it's about, from a server before 1.30: everything
    /// waiting for lines is dropped, and the window says so.
    fn refused_anything(&mut self, replica: &Replica) {
        let dropped = !self.waiting.is_empty() || self.copying.is_some();
        self.cancel_vim_wait();
        self.done_copying();
        self.refused = (self.panes.iter())
            .filter_map(|p| p.doc)
            .filter_map(|id| Some((id, replica.doc(id)?.generation)))
            .collect();
        if dropped && let Some(said) = &mut self.said {
            said.push_str(": what waited for lines was dropped");
        }
    }

    fn shown(&self, replica: &Replica, id: ObjectId) -> Option<Doc> {
        self.prediction.shown(replica, id)
    }

    fn clamp(&mut self, replica: &Replica) {
        self.lay_out();
        for i in 0..self.panes.len() {
            // One not known yet has no length to keep the place inside.
            if let Some(id) = self.panes[i].doc
                && let Some(doc) = self.shown(replica, id).filter(|d| d.known)
            {
                self.panes[i].clamp(&doc);
            }
        }
    }

    /// Draws the window into `grid`, at the window's size, in its theme and with the client's
    /// `measure`, and keeps where presses land.
    pub fn draw(&mut self, replica: &Replica, grid: &mut Grid, measure: &dyn Measure) {
        self.draw_at(replica, grid, measure, std::time::Instant::now());
    }

    pub(super) fn draw_at(
        &mut self,
        replica: &Replica,
        grid: &mut Grid,
        measure: &dyn Measure,
        now: std::time::Instant,
    ) {
        *grid = Grid::new(self.size.0, self.size.1, self.theme.text);
        // Where only cells show, what's painted for pixels is in them too: a button's fill.
        grid.with_cells(measure.in_cells(), |grid| {
            self.draw_whole(replica, grid, measure, now);
        });
    }

    fn draw_whole(
        &mut self,
        replica: &Replica,
        grid: &mut Grid,
        measure: &dyn Measure,
        now: std::time::Instant,
    ) {
        self.page.drawn.clear();
        self.page.painting.clear();
        self.selection_bar.begin();
        if let Some(q) = self.ask.as_mut() {
            q.drawn = None;
        }
        if self.drawn_cell != measure.cell_pixels() {
            self.drawn_cell = measure.cell_pixels();
            self.let_go_of_drags();
        }
        for p in &mut self.programs {
            p.conversation.review.get_mut().begin();
            p.conversation.card.get_mut().begin(now);
        }
        self.consent.begin();
        self.comments.drew = false;
        let theme = self.theme;
        let look = Look {
            theme: &theme,
            measure,
        };
        let (w, h) = self.size;
        // Rows of Cellix's own, taller than the terminal's line, as the frame route's grid
        // says: a field or a button then stands in the middle of its row.
        grid.roomy = crate::measures::roomy(measure);
        // The terminal's padding at the right is the frame's, as on the frame route.
        grid.edge = Some(theme.activity.bg);
        self.hits.clear();
        self.tree.area = None;
        let sheet = measure
            .cell_pixels()
            .filter(|_| !measure.in_cells())
            .map(|(col, _)| (col, crate::measures::line_pixels(measure)));
        if self.views_above == measure.in_cells() || self.side.sheet != sheet {
            self.side.sheet = sheet;
            self.views_above = !measure.in_cells();
            self.lay_out();
        }
        self.look(replica, measure);
        let layout = self.layout();
        let agents = self.agents_layout();
        let active = self.active();
        let hover = self.hover;
        self.todos.offer(replica, &theme);
        self.outline.drawn = None;
        self.source.drawn = None;
        self.source.new_cards.clear();
        self.todos.drawn.clear();
        self.compass.begin();
        if let Some(area) = layout.tree {
            // The sidebar sits on the window frame. Keep the editor and
            // any page beside it on their own sheet.
            let theme = theme.on_frame();
            let look = Look {
                theme: &theme,
                measure,
            };
            self.draw_views(grid, look, replica, (layout.frame, area));
            let painted = grid.paint.len();
            if self.source.shown {
                self.draw_source(grid, area, replica, look);
            } else if self.compass.sidebar {
                self.draw_compass_side(grid, area, replica, look);
            } else if self.outline.shown {
                let line = self.panes.get(self.focus).map(|p| p.view().caret.0);
                self.outline.draw(grid, area, line, hover, measure, &theme);
            } else if self.agent_context.shown {
                let panel = &mut self.agent_context;
                panel.view.draw(grid, area, hover, measure, &theme);
                panel.drawn = Some(panel.view.page.serial);
            } else if self.todos.shown {
                self.todos.draw(grid, area, hover, measure, &theme);
            } else if self.project.shown {
                // Keep the search caret for Esc, but only the palette has the keyboard.
                let focus = self.project.panel.focus;
                if self.palette.is_open() {
                    self.project.panel.focus = None;
                }
                self.project.panel.draw(grid, area, hover, measure, &theme);
                self.project.panel.focus = focus;
            } else {
                let new_keys =
                    (self.bindings).hint(cellix_input::Command::NewDocument, "Ctrl+N", false);
                let about = (hover, new_keys.as_deref());
                let area = self.draw_timeline(grid, area, look);
                (self.tree).draw(look, replica, area, about, grid, &mut self.hits);
            }
            if area.y > 1 {
                crate::tree::raise_heading(grid, painted, area);
            }
        } else if layout.tabs.x > layout.frame && !agents {
            let theme = theme.on_frame();
            let look = Look {
                theme: &theme,
                measure,
            };
            let beside = Rect::new(layout.tabs.x, 0, 0, layout.status.y);
            self.draw_views(grid, look, replica, (layout.frame, beside));
        }
        // The page that stands where the files do, alone on the tab row (`Window::over`).
        let over = self.over();
        let page = over.is_some() || agents;
        if agents {
            grid.fill(Rect::new(0, 0, w, h), theme.activity);
            self.draw_agents_header(look, replica, grid);
        }
        match over {
            Some(Over::Setup) => self.draw_setup(look, replica, layout.tabs, grid),
            Some(Over::Settings) => _ = self.draw_settings(look, replica, layout.tabs, grid),
            Some(Over::Compass) => _ = self.draw_compass(look, replica, &layout, grid),
            Some(Over::Review) => _ = self.draw_review(look, replica, &layout, grid),
            Some(Over::Task) => self.draw_task(look, grid),
            None => {}
        }
        // Nothing of Review is read while it's behind another page, or something floats over it.
        let floats = self.worktree.is_some()
            || self.editing_runner()
            || self.comments.todo.is_some()
            || self.comments.inspecting.is_some()
            || question::asked(replica).is_some()
            || self.palette.is_open()
            || self.prompt.is_some()
            || self.discard_prompt();
        let floats = floats || (self.menu.is_some() && self.plan.choosing.is_none());
        if over != Some(Over::Review) || floats {
            self.review.read.drew(None);
        }
        if !page {
            self.draw_remote(grid, layout.tabs, measure);
            self.draw_path(replica, grid, layout.tabs, measure);
        }
        if !page || over == Some(Over::Task) {
            self.chrome.task =
                (self.task.as_ref()).map(|task| (task.title(measure), over == Some(Over::Task)));
            chrome::Chrome::draw_tab_row(look, layout.tabs, grid);
            let mut strip = self.file_strip(replica, measure);
            // Desktop has the button in its own bar.
            if self.foot.framed {
                strip = self.draw_sidebar_button(grid, look, strip);
            }
            if !page && self.plan_in_front() {
                self.draw_plan_banner(grid, strip);
            } else {
                (self.chrome).draw_tabs(
                    look,
                    replica,
                    active,
                    (layout.tabs, strip),
                    hover,
                    grid,
                    &mut self.hits,
                );
            }
        }
        if !page {
            self.draw_start(replica, &layout, look, grid);
        }
        for (i, area) in layout.panes.iter().enumerate() {
            // Behind the one that has the window.
            if area.w == 0 {
                self.panes[i].set_area(*area);
                continue;
            }
            if page {
                self.panes[i].set_area(*area);
                continue;
            }
            let Some(id) = self.panes[i].doc else {
                self.panes[i].set_area(*area);
                if let Some((path, _)) = &self.panes[i].gone {
                    let right = area.right();
                    let missing = Style {
                        fg: theme.disabled,
                        ..theme.text
                    };
                    grid.put_str(area.x + 1, area.y, path, theme.text, right);
                    grid.put_str(area.x + 1, area.y + 1, GONE, missing, right);
                }
                continue;
            };
            if self.draw_preview_at(Some(i), id, grid, *area) {
                continue;
            }
            if let Some(doc) = self.shown(replica, id) {
                let focused = i == self.focus && !self.side.focused;
                let keys = !self.source.view.focused
                    && !self.project.focused()
                    && !self.finding.as_ref().is_some_and(|f| f.focused);
                let place = (*area, focused, keys);
                let page = self.draw_page(replica, (i, id), &doc, place, (&mut *grid, &theme));
                let finding = self
                    .finding
                    .as_ref()
                    .filter(|f| f.id == id && i == self.focus);
                // Plans and remote documents both need their whole paragraphs in view.
                let prose = self.remote.wraps(id)
                    || replica
                        .shell
                        .plan
                        .as_ref()
                        .is_some_and(|p| p.document == id);
                let stable = self.pending() == 0;
                let facts = (replica.shell.tabs.iter())
                    .find(|t| t.id == id)
                    .and_then(|t| t.facts.as_ref());
                let wrap = prose
                    || (replica.minor >= cellix_wire::state::WRAP_SINCE
                        && facts.is_some_and(|f| f.wrap));
                self.panes[i].set_wrap(wrap, stable);
                self.panes[i].indent = facts.map_or(0, |f| f.indent as usize);
                self.panes[i].hover = hover.filter(|_| !floats);
                self.panes[i].sticky = facts.map_or(0, |f| usize::from(f.sticky));
                self.panes[i].map =
                    !page && !prose && !measure.in_cells() && facts.is_some_and(|f| f.map);
                if !page {
                    self.panes[i].draw(look, &doc, *area, (focused, keys, finding), grid);
                    self.draw_map(i, doc.head.lines, grid, &theme);
                }
                if !page && replica.minor >= cellix_wire::source::SINCE && stable && !prose {
                    self.source
                        .draw_cards(grid, look, &doc, (i, &self.panes[i]), hover);
                }
            }
            self.hits.push((
                *area,
                Hit::Text {
                    pane: i,
                    line: 0,
                    column: 0,
                },
            ));
        }
        let mut cramped = None;
        if let Some(area) = layout.side {
            // The + stays lit for its menu, including while the pointer is over a row.
            let strip_hover = self.menu.as_ref().map_or(hover, |menu| menu.from);
            let from = grid.painted_so_far();
            let kept = self.side_room(replica, area, measure);
            let grouped = !self.side.group_rects(area).is_empty();
            if grouped {
                self.draw_groups(look, replica, (area, kept), strip_hover, grid);
                (self.side).draw_groups_edge(look, area, grid, &mut self.hits);
            } else {
                (self.side).draw_chrome(
                    look,
                    replica,
                    (area, kept),
                    strip_hover,
                    grid,
                    &mut self.hits,
                );
            }
            if self.side.shows(side::Panel::Agents) {
                self.draw_agents(
                    replica,
                    area,
                    grid,
                    measure,
                    !floats && self.plan.feedback.is_none(),
                );
            } else if self.side.shows(side::Panel::Problems) {
                let clear = !floats && self.plan.feedback.is_none();
                self.draw_problems(replica, area, grid, (measure, clear));
            } else if self.side.shows_ports() {
                self.draw_ports(
                    replica,
                    area,
                    grid,
                    measure,
                    !floats && self.plan.feedback.is_none(),
                );
            } else if self.side.shows(side::Panel::Comments) {
                self.draw_comments(
                    replica,
                    area,
                    grid,
                    measure,
                    !floats && self.plan.feedback.is_none(),
                );
            } else if let Some(id) = self.visible_image() {
                self.draw_preview_at(None, id, grid, area.screen());
            } else if let Some(part) =
                (self.programs.iter()).find(|p| Some(p.id) == self.side.active)
            {
                if !grouped {
                    self.draw_program(look, replica, (part, area.body), self.side.focused, grid);
                }
                // Under the tabs' line, which was drawn first here.
                if !grouped
                    && (replica.program(part.id)).is_some_and(|p| p.head.conversation.is_none())
                {
                    let ground = theme.sidebar.bg;
                    crate::measures::inset_program(grid, area.body, from, ground, measure);
                    self.draw_pane_lines(look, replica, (area, part.id), grid);
                }
                if part.permission_well().is_none_or(|r| r.h == 0)
                    && let Some(chat) = replica
                        .program(part.id)
                        .and_then(|p| p.head.conversation.as_ref())
                    && let Some(ask) = &chat.permission
                    && !ask.lines.is_empty()
                {
                    // The button row may not even exist. Put the instruction
                    // where there's room across the whole window.
                    // Maximizing gives this pane width and no height, so it's offered only
                    // where width is what the command wants for.
                    let full = self.side.open_area(self.size, 0, true);
                    let by = full.body.w.saturating_sub(area.body.w);
                    // Under the file it gives it the file's rows too.
                    let taller = area.under && full.body.h > area.body.h;
                    let helps = !self.side.maximized
                        && (taller
                            || by > 0 && part.permission_shows_if_wider(ask, by, look.measure));
                    let command = crate::acp::asks_command(&ask.heading);
                    cramped = Some((crate::acp::cramped_words(command, !helps), helps));
                }
            }
            // The window's own ground between the file and the pane, as on frames. Last, as cards
            // fill their whole panel, this column too.
            grid.fill(area.divider, theme.activity);
            if area.under {
                self.side.draw_stacked_lines(look, area, grid);
                // First of all, over the file's last row. The rest of its own row comes last.
                let line = Rect::new(area.tabs.x, area.tabs.y - 1, area.tabs.w, 1);
                self.hits.insert(0, (line, Hit::SideLine));
            }
        }
        self.draw_corner(grid, look, replica);
        self.draw_plan(
            replica,
            grid,
            measure,
            !floats && self.plan.feedback.is_none(),
        );
        // Where there are pictures the file and the side pane are sheets on the frame, as the
        // frame route draws them: their edges after what's on them, before what floats over.
        if !measure.in_cells() && !agents {
            sheet_edges(&theme, &layout, w, grid);
        }
        if let Some(area) = layout.side {
            self.side.draw_drag(look, area, grid);
        }
        self.draw_stopped(grid, look, replica);
        // As the frame route's status row: what's said at the left, where the caret is at the
        // right, and no path, which the tab names.
        let mut details = Vec::new();
        if let Some(status) = self.preview_status() {
            details.push(status);
        } else if let Some(id) = active.filter(|id| (!page || agents) && !self.preview_tab(*id)) {
            let mut caret = String::new();
            let view = self.panes[self.focus].view();
            let (line, column) = view.caret;
            // An edit the server hasn't answered yet.
            if !self.prediction.is_empty() {
                caret.push_str("·  ");
            }
            caret.push_str(self.vim.mode());
            caret.push_str(&format!(
                "Ln {}, Col {}",
                line + 1,
                column.saturating_add(1)
            ));
            details.push(caret);
            details.extend(self.zoom_words(replica));
            details.extend(foot::facts(replica, id, self.words.as_ref()));
        }
        let mut said = Vec::new();
        let count;
        let command = self.vim.line();
        if let Some(line) = command.as_deref().filter(|_| !page && !self.side.focused) {
            said.push(line);
        } else if let Some(words) = &self.said {
            let warning = replica
                .comments
                .as_ref()
                .and_then(|s| s.checks.warning.as_ref());
            if self.compact()
                && let Some(warning) = warning.filter(|w| w.detail == *words)
            {
                // Leave the full reason and backup path in the Comments pane.
                said.push(warning.reason.said().0);
            } else {
                said.push(self.source.status(words, w));
            }
        } else if let Some(pane) = self.panes.get(self.focus)
            && !pane.additional.is_empty()
            && !page
            && !self.side.focused
        {
            count = format!("{} selections", pane.additional.len() + 1);
            said.push(&count);
        }
        let tracking;
        if let Some(n) = self.suggestion_count(replica)
            && !self.side.focused
            && !page
            && self.said.is_none()
            // A page shows its suggestions, with their buttons, as on frames.
            && !self.page_marks(replica)
        {
            tracking = match n {
                _ if w < 78 => "Tracking".to_string(),
                0 => "Track changes is on".to_string(),
                _ => {
                    let noun = if n == 1 { "suggestion" } else { "suggestions" };
                    let hint = if w >= 120 { " · accept or reject" } else { "" };
                    format!("Tracking · {n} {noun}{hint}")
                }
            };
            said.push(&tracking);
        }
        if self.vim.need.is_some() {
            said.insert(0, "Waiting for lines… Esc to cancel");
        } else if !self.waiting.is_empty() && !self.vim.busy() {
            said.push("Waiting for the file's lines…");
        }
        // A picture replaces the editor but leaves the workspace bar and
        // its actions intact. Never show the hidden file's caret or status.
        let inspecting = self.comments.inspecting.is_some();
        let mut said = said.join("  ");
        if inspecting {
            *grid = Grid::new(w, h, theme.text);
            grid.roomy = crate::measures::roomy(measure);
            grid.edge = Some(theme.activity.bg);
            self.hits.clear();
            self.draw_inspection(replica, grid, measure);
            said.clear();
            details.clear();
        }
        if said.is_empty()
            && !inspecting
            && let Some(hidden) = self.hidden_said(replica)
        {
            said = hidden;
        }
        let cramped = cramped.filter(|_| !inspecting);
        if let Some((words, _)) = cramped {
            said = words.to_owned();
            details.clear();
        }
        // Before that an agent needs you: nothing else on the screen shows that a change waits.
        let change = replica.shell.change_waits && over != Some(Over::Review) && !inspecting;
        if change && said == crate::foot::PROPOSING {
            said.clear();
        }
        let change = change && said.is_empty();
        let attention = said.is_empty() && !change && self.foot.waiting > 0 && !inspecting;
        if attention {
            said = format!("An agent needs you ({})", self.foot.waiting);
        }
        if said.is_empty()
            && !inspecting
            && !change
            && over.is_none()
            && let Some(doc) = self.file().and_then(|id| replica.doc(id))
            && let Some(words) = doc.problem_words(self.panes[self.focus].view().caret.0)
        {
            said = words.to_owned();
        }
        if said.is_empty() && !inspecting && over == Some(Over::Review) {
            said = self.reviewing_said();
        }
        // Hints only help a window with nothing in it yet.
        let empty = replica.shell.start.is_some() && !agents && !self.covered();
        if said.is_empty() && !inspecting && empty && !change {
            said = self.start_hints();
        }
        // As the frame route's foot: the branch and the count of problems at its start, and
        // Workspaces, Compass, the bell, Settings and Quit at its end, by the same pixels.
        let y = layout.status.y;
        self.place_foot(replica, measure);
        let to = self.foot_words_to();
        grid.fill(
            Rect::new(layout.status.x, y, layout.status.w, 1),
            theme.status,
        );
        let first = grid.painted_so_far();
        let mut from = self.draw_foot_start(look, replica, (y, to.0), grid);
        // What an agent's browser does comes before any other words, as on frames: a press on it
        // is how the person takes over.
        let browsing = self.browsing(replica).filter(|_| !inspecting).map(|line| {
            said.clone_from(&line.words);
            chrome::Browse {
                acts: line.emulating == 0,
                hover: self.hover.filter(|_| !self.foot.desktop),
                one_row: !self.foot.bar_row,
            }
        });
        let change = change && browsing.is_none();
        if change {
            let whole = (self.bindings)
                .hint(cellix_input::Command::OpenDiff, "Ctrl+G", false)
                .map_or(crate::foot::CHANGE_WAITS.to_string(), |key| {
                    format!("{} · {key} shows it", crate::foot::CHANGE_WAITS)
                });
            // The longest wording that fits beside the caret's place, as on frames.
            let span = |words: &str| measure.width(words, crate::foot::STATUS_FONT).ceil() as u16;
            let taken = from + 5 + details.last().map_or(0, |last| span(last) + 4);
            said = [whole.as_str(), crate::foot::CHANGE_WAITS]
                .into_iter()
                .find(|words| taken + span(words) <= to.0)
                .unwrap_or(crate::foot::CHANGE_WAITS_SHORT)
                .to_string();
        }
        let attention = (attention || change) && browsing.is_none();
        // Quietly, when nothing else is said: which other windows have the workspace open. The
        // details give way to it, but for the caret's.
        if said.is_empty() && !inspecting {
            let span = |words: &str| measure.width(words, crate::foot::STATUS_FONT).ceil() as u16;
            let taken = from + 5 + details.last().map_or(0, |last| span(last));
            let words = (replica.elsewhere.iter()).find(|words| taken + span(words) <= to.0);
            said = words.cloned().unwrap_or_default();
        }
        // It's an agent that waits too, so it keeps that line's mark and colour.
        let attention = attention || cramped.is_some();
        if let Some(words) = (replica.shell.waits.as_ref().map(|w| w.0.as_str()))
            .filter(|_| !inspecting && w >= crate::tree::COMPACT_WIDTH)
            .filter(|words| {
                foot::waits_fit(measure, words, (&said, &details, attention), (from, to.0))
            })
        {
            from = crate::foot::draw_waits(grid, (from, y, to.0), words, &theme);
        }
        let words = (said.as_str(), details.as_slice(), attention);
        let (fits, pressed) = (self.chrome).draw_status(look, words, (from, to), y, grid, browsing);
        if let Some((start, end)) = pressed {
            let area = Rect::new(start, y, end.saturating_sub(start), 1);
            self.hits.push((area, Hit::Browsing));
        }
        self.draw_zoom_words(grid, look, (&details, fits), (to, y));
        if change {
            let wide = measure.width(&said, crate::foot::STATUS_FONT).ceil() as u16 + 2;
            let width = wide.min(to.0.saturating_sub(from)).max(1);
            (self.hits).push((Rect::new(from, y, width, 1), Hit::Foot(FootItem::Change)));
        }
        if let Some((words, _)) = cramped.filter(|(_, helps)| *helps) {
            let width = (words.len() as u16 + 2).min(to.0.saturating_sub(from));
            self.hits
                .push((Rect::new(from, y, width, 1), Hit::MaximizeSide));
        }
        self.draw_foot_end(look, replica, y, grid);
        self.foot_paint = (first, grid.painted_so_far());
        // Time behind a menu, another page or a question never counts towards
        // the wait before a person can set aside a recorded approval.
        if (over != Some(Over::Setup)
            || self.menu.is_some()
            || self.palette.is_open()
            || self.prompt.is_some()
            || self.discard_prompt()
            || question::asked(replica).is_some())
            && let Some(part) = &mut self.setup
        {
            part.unseen();
        }
        if inspecting {
            let pointer = self.hover.map(|_| self.pointer);
            self.asking.draw(
                look,
                question::asked(replica),
                Rect::new(0, 0, w, h),
                pointer,
                grid,
            );
            return;
        }
        let mut popup_theme = theme;
        if measure.in_cells() {
            popup_theme.popup = theme.popup_ground(true);
        }
        if !floats && !page {
            self.draw_selection_bar(
                replica,
                grid,
                Look {
                    theme: &popup_theme,
                    measure,
                },
            );
        }
        if !floats && !page {
            self.draw_ask(
                grid,
                Look {
                    theme: &popup_theme,
                    measure,
                },
            );
        }
        // Over the file, as the frame route's, and pressed before what's under it.
        if let Some(area) = self.find_area() {
            self.mark_looked(replica, grid, measure);
            self.draw_find(look, grid);
            self.hits.insert(0, (area, Hit::Find));
        }
        // At the caret, over the file and its find bar, as on frames.
        if let Some(area) = self.suggest_area()
            && let Some(suggesting) = &self.suggesting
        {
            let items: Vec<(&str, &str)> = (suggesting.items.iter())
                .map(|s| (s.label.as_str(), s.kind.label()))
                .collect();
            let list = (items.as_slice(), suggesting.selected);
            crate::suggest::draw(grid, area, list, self.hover, &theme);
            self.hits.insert(0, (area, Hit::Suggest));
        }
        if self.todos.shown
            && !self.palette.is_open()
            && !floats
            && self.comments.todo.is_none()
            && let (Some(area), Some(hover)) = (layout.tree, self.hover)
            && area.contains(hover.0, hover.1)
        {
            self.todos.draw_tip(grid, area, hover, measure, &theme);
        }
        self.offers.clear();
        if !floats {
            self.draw_glance(grid, look, replica);
            self.draw_offer(grid, look, replica);
            self.draw_consent(grid, look, replica);
        }
        if !floats && question::asked(replica).is_none() {
            self.draw_held_tab(look, replica, grid);
            self.draw_held_file(look, replica, grid);
        }
        if !floats
            && self.menu.is_none()
            && !self.palette.is_open()
            && question::asked(replica).is_none()
            && let Some((x, y)) = hover
            && let Some(area) = layout.side
            && area.tabs.contains(x, y)
            && let Some((button, Hit::MaximizeSide)) = self.hit_cell(x, y)
        {
            self.side.zoom_tip(grid, look, area.tabs, button);
        }
        if !floats
            && self.menu.is_none()
            && !self.palette.is_open()
            && question::asked(replica).is_none()
        {
            self.sidebar_tip(grid, look);
            self.memory_tip(grid, look, replica);
            self.zoom_tip(grid, look);
            self.corner_tip(grid, look);
            self.side_tab_tip(grid, look, replica);
            self.icon_tip(grid, look, replica);
            self.problem_tip(replica, grid, measure);
        }
        if !floats && !self.palette.is_open() {
            self.draw_hover(grid);
            self.draw_call(grid, measure);
        }
        self.caret_menu(replica, measure, !floats);
        self.fixes_menu(measure, !floats);
        self.machine_menu(measure, !floats);
        self.reviewer_menu(measure, !floats);
        self.starter_menu(measure, !floats);
        self.offered_menu(replica, measure, !floats);
        self.layout_menu(replica, measure, !floats);
        self.comment_agent_menu(measure);
        self.remote_menu(measure);
        self.todos.deletion_drawn = self.deleting_todo();
        self.draw_linked_todo(grid, measure);
        // A link's menu, over everything but the palette and the question, as on frames.
        let picking = self.page_picker.is_some() && self.page_tools_row(replica).is_some();
        // The keys are the menu's, so no caret shows through it, as on frames.
        if self.menu.is_some() || picking {
            (grid.caret, grid.cursor) = (None, None);
        }
        if let Some(menu) = &mut self.menu {
            let screen = Rect::new(0, 0, w, h);
            menu.settle_over(grid, &popup_theme, measure, screen);
            menu.draw(grid, menu.pointer, &popup_theme);
        }
        if picking {
            self.draw_page_picker(grid, &popup_theme);
        }
        if let Some(picker) = &self.comments.emoji {
            picker.draw(grid, self.hover, measure, &theme);
        }
        let hover = self.hover.map(|(x, _)| (x, self.pointer.1));
        let screen = self.palette_screen(measure);
        // Preserve the selected row's contrast on a tinted light console.
        if measure.in_cells() && popup_theme.is_light() {
            popup_theme.pick = crate::theme::mix(popup_theme.popup, popup_theme.accent, 0.18);
        }
        (self.palette).draw(grid, screen, hover, (measure, &popup_theme));
        self.draw_prompt(replica, grid, screen, measure);
        self.draw_discard(grid, measure, question::asked(replica).is_none());
        self.draw_plan_feedback(grid, measure, question::asked(replica).is_none());
        self.draw_runner(grid, measure);
        self.draw_worktree(grid, measure);
        // The workspace's question, over all of it, as a frame window shows it.
        let pointer = self.hover.map(|_| self.pointer);
        let screen = self.question_screen(replica, Rect::new(0, 0, w, h));
        let question =
            question::asked(replica).or_else(|| self.page.confirm.as_ref().map(|(q, _)| q));
        (self.asking).draw(look, question, screen, pointer, grid);
        let covered = floats
            || self.plan.feedback.is_some()
            || self.menu.is_some()
            || self.comments.emoji.is_some();
        for p in &mut self.programs {
            p.conversation
                .review
                .get_mut()
                .finish(grid, covered || question::asked(replica).is_some());
            p.conversation.card.get_mut().finish(grid, covered);
        }
        self.consent.finish(grid);
    }

    /// The pointer for what's under it, as the frame route's (`App::pointer`): a bar over the
    /// editor's text and a program's, a hand over what a press acts on (the tab rows and the
    /// tree), the two-way arrow on the side pane's line and while it's dragged, and the arrow
    /// elsewhere and while a question, the palette or a menu stands over the window. Clients ask for
    /// it after each input.
    pub fn pointer(&self, replica: &Replica) -> Pointer {
        let across = if self.layout().side.is_some_and(|side| side.under) {
            Pointer::NsResize
        } else {
            Pointer::EwResize
        };
        if self.side.dragging {
            return across;
        }
        if let (Some(pointer), true) = (self.cut_pointer(None), self.side.cut.is_some()) {
            return pointer;
        }
        let Some((x, y)) = self.hover else {
            return Pointer::Default;
        };
        if question::asked(replica).is_some()
            || self.palette.is_open()
            || self.prompt.is_some()
            || self.discard_prompt()
            || self.menu.is_some()
        {
            return Pointer::Default;
        }
        if self.worktree.is_some() || self.editing_runner() || self.comments.todo.is_some() {
            return Pointer::Default;
        }
        if self.comments.inspecting.is_some() {
            return if self.over_close_picture(x, y) {
                Pointer::Pointer
            } else {
                Pointer::Default
            };
        }
        if let Some(picker) = &self.comments.emoji {
            return if picker.at(x, y).is_some() {
                Pointer::Pointer
            } else if picker.area().contains(x, y) && y == picker.area().y {
                Pointer::Text
            } else {
                Pointer::Default
            };
        }
        let layout = self.layout();
        if self.project.shown
            && let Some(area) = layout.tree.filter(|t| t.contains(x, y))
        {
            return match self.project.panel.hit(area, x, y) {
                Some(crate::search::Hit::Field(_)) => Pointer::Text,
                Some(_) => Pointer::Pointer,
                None => Pointer::Default,
            };
        }
        if self.plan.points(x, y) {
            return Pointer::Pointer;
        }
        if self.over().is_none()
            && let Some(pointer) = self.cut_pointer(Some((x, y)))
        {
            return pointer;
        }
        let over = |r: Rect| r.contains(x, y);
        if let Some(button) = self.over_consent() {
            return if button {
                Pointer::Pointer
            } else {
                Pointer::Default
            };
        }
        if let Some(button) = self.over_offer() {
            return if button {
                Pointer::Pointer
            } else {
                Pointer::Default
            };
        }
        if self.over_stopped() || self.selection_bar.points(x, self.pointer.1) {
            return Pointer::Pointer;
        }
        // With Ctrl or Cmd held, a hand over what a press there opens, as on frames.
        if self.opens_links && self.link_at_page(self.pointer.0, y).is_some() {
            return Pointer::Pointer;
        }
        if self.opens_links
            && layout.side.is_some_and(|s| over(s.body))
            && (self.named_at(replica, self.pointer.0, self.pointer.1))
                .is_some_and(|named| named.looks_openable())
        {
            return Pointer::Pointer;
        }
        match self.hit(x, y) {
            Some(Hit::SideLine) => across,
            // The bar's words take a bar, as a box's do; its buttons and switches the arrow,
            // as the frame route's.
            Some(Hit::Find) => {
                let area = self.find_area().unwrap_or_default();
                let find = self.finding.as_ref().map(|f| &f.find);
                let chevron = find.is_some_and(crate::find::Find::replaces);
                let (field, switches, ..) = crate::find::layout(area, chevron);
                // The replace row's box is as wide as the query's, straight under it.
                let replacing = find.is_some_and(|f| f.replace.is_some());
                let with = Rect::new(field.x, area.y + 1, field.w, 1);
                if (field.contains(x, y) && x < switches) || (replacing && with.contains(x, y)) {
                    Pointer::Text
                } else {
                    Pointer::Default
                }
            }
            Some(Hit::Text { pane, .. })
                if !self.on_page(pane)
                    && (self.panes[pane].fold_spot(self.pointer.0, y).is_some()
                        || self.panes[pane].pin_at(y).is_some()) =>
            {
                Pointer::Pointer
            }
            Some(Hit::Text { .. }) => Pointer::Text,
            // A hand over what a press on the page does, the arrow elsewhere on it.
            Some(Hit::Setup) => match self.setup.as_ref().and_then(|part| part.hit(x, y)) {
                Some(cellix_wire::setup::Hit::Field(_)) => Pointer::Text,
                Some(_) => Pointer::Pointer,
                None => Pointer::Default,
            },
            Some(Hit::Settings) => {
                let area = self.settings_area().unwrap_or_default();
                let page = self.settings.as_ref().map(|part| &part.page);
                match page.and_then(|page| page.control_at(area, x, y)) {
                    Some(_) => Pointer::Pointer,
                    None => Pointer::Default,
                }
            }
            Some(_) => Pointer::Pointer,
            None if over(layout.tabs)
                || layout.tree.is_some_and(over)
                || layout.side.is_some_and(|s| over(s.tabs)) =>
            {
                Pointer::Pointer
            }
            // A page over the panes has no text to place a caret in.
            None if self.over().is_some() && Self::compass_area(&layout).is_some_and(over) => {
                Pointer::Default
            }
            // The arrow over a scrollbar, as over the frame route's.
            None if self.scrollbar_at(x, y).is_some() => Pointer::Default,
            None if self.side.shows(side::Panel::Agents)
                && layout.side.is_some_and(|s| over(s.body)) =>
            {
                if self.agents.points(x, y) {
                    Pointer::Pointer
                } else {
                    Pointer::Default
                }
            }
            None if self.side.shows(side::Panel::Problems)
                && layout.side.is_some_and(|s| over(s.body)) =>
            {
                let area = layout.side.unwrap();
                match self.problems_points(replica, area, y) {
                    true => Pointer::Pointer,
                    false => Pointer::Default,
                }
            }
            None if self.side.shows_ports() && layout.side.is_some_and(|s| over(s.body)) => {
                if self.ports.points(x, y) {
                    Pointer::Pointer
                } else {
                    Pointer::Default
                }
            }
            None if layout.panes.iter().any(|p| over(*p))
                || layout.side.is_some_and(|s| over(s.body)) =>
            {
                Pointer::Text
            }
            None => Pointer::Default,
        }
    }

    /// The button at a cell and where it stands, as the last draw laid it out.
    fn hit_cell(&self, x: u16, y: u16) -> Option<(Rect, Hit)> {
        (self.hits.iter())
            .find(|(cell, _)| cell.contains(x, y))
            .copied()
    }

    /// What a press at a cell acts on, as the last draw laid it out.
    pub fn hit(&self, x: u16, y: u16) -> Option<Hit> {
        let fine = if self.pointer.0 as u16 == x {
            self.pointer.0.max(0.0)
        } else {
            f32::from(x)
        };
        self.hit_at(fine, y)
    }

    /// A press or drag has its own point within the cell, even when there
    /// was no preceding move or it was over a different part of the letter.
    fn hit_at(&self, fine: f32, y: u16) -> Option<Hit> {
        let x = fine as u16;
        let (_, hit) = self.hits.iter().find(|(r, _)| r.contains(x, y))?;
        Some(match *hit {
            Hit::Text { pane, .. } => {
                let (line, column) = if self.on_page(pane) {
                    self.page_place(pane, (fine, y))?
                } else {
                    self.panes[pane].place_near(fine, y)?
                };
                Hit::Text { pane, line, column }
            }
            other => other,
        })
    }

    /// Takes the person's input, placed with the client's `measure`, as the window was drawn.
    /// What was last drawn is on the person's screen now: a question in it can be answered.
    pub fn presented(&mut self) {
        self.presented_at(std::time::Instant::now());
    }

    /// What was last drawn went on the person's screen at `now` (`presented`).
    pub fn presented_at(&mut self, now: std::time::Instant) {
        self.page.visible.clone_from(&self.page.painting);
        self.selection_bar.present();
        if let Some(q) = self.ask.as_mut() {
            q.present();
        }
        self.page.menu_seen = self.menu.is_some();
        self.outline.visible = self.outline.drawn;
        self.source.present();
        self.compass.present();
        self.readers.present(&self.hits);
        self.todos.presented(now);
        self.comments.presented();
        self.asking.presented(now);
        self.plan.presented(now);
        if let Some(part) = &mut self.setup {
            part.presented(now);
        }
        self.review.read.presented(now);
        for p in &mut self.programs {
            p.conversation.review.get_mut().presented(now);
            p.conversation.card.get_mut().presented(now);
        }
        self.consent.presented(now);
        if let Some(q) = &mut self.review.asking {
            q.shown = q.drawn;
        }
    }

    /// The screen shows none of this window now, behind another or covered: a question in
    /// it waits to be presented again.
    pub fn unseen(&mut self) {
        if let Some(q) = self.ask.as_mut() {
            q.visible = None;
        }
        self.page.visible.clear();
        self.selection_bar = Default::default();
        self.page.menu_seen = false;
        self.readers.unseen();
        self.outline.visible = None;
        self.compass.unseen();
        self.source.unseen();
        self.todos.unseen();
        self.comments.unseen();
        self.asking.unseen();
        self.plan.unseen();
        if let Some(part) = &mut self.setup {
            part.reset_wait();
        }
        self.review.read.unseen();
        for p in &mut self.programs {
            p.conversation.review.get_mut().unseen();
            p.conversation.card.get_mut().unseen();
        }
        self.consent.unseen();
        if let Some(q) = &mut self.review.asking {
            q.shown = false;
            q.drawn = false;
        }
    }

    /// When the window wants drawing again by itself: its question's button refused for
    /// coming too soon can be pressed then, or Review's Keep.
    pub fn wake(&self) -> Option<std::time::Instant> {
        (self.asking.wake().into_iter())
            .chain(self.review.read.wake())
            .chain(self.language.wake())
            .chain(self.standing.wake())
            .chain(self.held_wake())
            .chain(
                self.programs
                    .iter()
                    .filter_map(|p| p.conversation.card.borrow().wake()),
            )
            .min()
    }

    /// A one-line box takes the first line as one edit. Replaying a paste as
    /// keys could run a command on Enter or press a Settings control on Space.
    pub fn paste(&mut self, replica: &mut Replica, text: &str, measure: &dyn Measure) -> Vec<Out> {
        if self.comments.inspecting.is_some()
            || question::asked(replica).is_some()
            || self.page.confirm.is_some()
        {
            return Vec::new();
        }
        if self.worktree.is_some() {
            return self.worktree_input(replica, &Input::Text(text.to_owned()), measure);
        }
        if self.editing_runner() {
            return self.runner_input(replica, &Input::Text(text.to_owned()), measure);
        }
        if self.comments.todo.is_some() {
            if self.palette.choosing_picture() {
                self.palette
                    .paste(text.split(['\r', '\n']).next().unwrap_or_default());
                return Vec::new();
            }
            return self.todo_input(replica, &Input::Text(text.to_owned()), measure);
        }
        if let Some(launch) = self.launching.as_mut() {
            launch.paste(cellix_wire::Paste::Text(text.to_owned()));
            return Vec::new();
        }
        self.comments.undo_keys = false;
        let line = text.split(['\r', '\n']).next().unwrap_or_default();
        if self.ask_paste(text) {
            return Vec::new();
        }
        if self.comments.writing.is_some() && self.palette.is_open() {
            self.palette.paste(line);
            return Vec::new();
        }
        if self.comments.writing.is_some() && self.menu.is_some() {
            return Vec::new();
        }
        if self.comments.writing.is_some() {
            return self.comment_draft_input(replica, &Input::Text(text.to_owned()), measure);
        }
        if let Some(field) = &mut self.plan.feedback {
            field.insert(line);
        } else if self.discard_prompt() {
            if let Some(q) = &mut self.review.asking {
                q.field.insert(line);
            }
        } else if self.palette.is_open() {
            self.palette.paste(line);
        } else if let Some((_, field)) = &mut self.prompt {
            field.insert(line);
        } else if self.menu.is_some() || self.plan.choosing.is_some() {
            // A pasted letter must not choose a menu item either.
            return Vec::new();
        } else if self.project.focused() && self.over().is_none() && self.opening_setup.is_none() {
            return self.input(replica, &Input::Text(text.to_owned()), measure);
        } else if self.opening_setup.is_some() {
            self.setup_text(line);
        } else if let Some(part) = &mut self.settings
            && !self.side.focused
        {
            part.page.filter.insert(line);
            part.page.found_top = 0;
            part.page.focus = None;
        } else if self.setup_text(line) {
            return Vec::new();
        } else if let Some(page) = &mut self.compass.page {
            if page.brief.typing {
                page.brief.question.insert(line);
            }
        } else if self.side.focused
            && self.layout().side.is_some()
            && let Some(id) = self.side.active
        {
            self.said = None;
            return self.paste_program(replica, id, cellix_wire::Paste::Text(text.to_owned()));
        } else {
            return self.input(replica, &Input::Text(text.to_string()), measure);
        }
        self.said = None;
        self.watch(replica)
    }

    pub fn input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        self.input_at(replica, input, measure, std::time::Instant::now())
    }

    /// Whether something on the screen takes an answer only once it has stood there: a
    /// question, a plan, a proposed change or an agent's card. Where a press lands on it must
    /// be known, so the terminal is asked its size before input acts.
    pub fn timing(&self) -> bool {
        self.asking.up()
            || self.ask.as_ref().is_some_and(|q| q.visible.is_some())
            || self.plan.up()
            || self.review.read.up()
            || self.review.asking.as_ref().is_some_and(|q| q.shown)
            || self.consent.up()
            || (self.programs.iter())
                .any(|p| p.conversation.card.borrow().up() || p.conversation.review.borrow().up())
    }

    /// Take a press at the time supplied by the same clock as presented_at.
    pub fn input_at(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
        now: std::time::Instant,
    ) -> Vec<Out> {
        let before = self.in_view(replica);
        let press = self.press_on_file(replica, input);
        let out = self.input_within(replica, input, measure, now);
        if let Some((caret, side)) = press
            && side == self.layout().side.is_some()
            && self.press_on_file(replica, input).is_some()
        {
            self.light_comment(replica, caret);
        }
        self.vim_target();
        self.keep_in_view(&before, replica);
        out
    }

    fn input_within(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
        now: std::time::Instant,
    ) -> Vec<Out> {
        self.input_at = now;
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        {
            let at = (x.max(0.0) as u16, y.max(0.0) as u16);
            // One on Find's own bar is neither's.
            if !self.find_area().is_some_and(|bar| bar.contains(at.0, at.1)) {
                self.pressed_side =
                    (self.layout().side).is_some_and(|side| side.panel().contains(at.0, at.1));
            }
        }
        if let Some(out) = self.stop_turns(replica, input) {
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left | MouseKind::Up,
            ..
        } = input
        {
            self.selection_bar.dragging = false;
        }
        if self.hold_drag(replica, input, now) {
            return Vec::new();
        }
        let raised = self.on_sidebar_heading(input);
        let input = raised.as_ref().unwrap_or(input);
        let file_drag = self.file_drag.take();
        if matches!(
            input,
            Input::Mouse {
                kind: MouseKind::ScrollUp | MouseKind::ScrollDown,
                ..
            }
        ) {
            self.wheel_at = now;
        }
        // A fast reply can arrive between press and release. Finishing
        // the click or moving the pointer must leave its result readable.
        let passive = matches!(
            input,
            Input::Mouse {
                kind: MouseKind::Move | MouseKind::Up,
                ..
            }
        );
        self.break_typing(input);
        if !passive {
            self.file_drop = None;
            self.starters = Default::default();
            self.agents.forget();
            self.palette.loading = None;
            self.said = None;
        }
        self.lay_out();
        if !passive
            && (self.definition.is_some()
                || self.project.target.is_some()
                || self.comments.target.is_some())
        {
            self.definition = None;
            if self.project.target.take().is_some() || self.comments.target.take().is_some() {
                self.comments.want = None;
                self.opening = None;
            }
        }
        if self.problem.is_some() && !self.continues_walk(input) {
            self.problem = None;
        }
        // Where the pointer is, for `pointer`, whoever takes the move, and while input waits.
        // A move alone, as on frames: a wheel or a press leaves what's lit where it was.
        if let Input::Mouse {
            kind: MouseKind::Move,
            x,
            y,
            ..
        } = input
        {
            self.hover = Some((x.max(0.0) as u16, y.max(0.0) as u16));
            self.pointer = (*x, *y);
        }
        if let Input::Mouse { mods, .. } = input {
            self.opens_links = mods.ctrl || mods.cmd;
        }
        self.follow_rest(replica, input, now);
        // Esc stops a file on its way to or from the terminal, before it means anything else.
        if replica.explorer.moving
            && matches!(input, Input::Key { key: Key::Esc, mods, .. } if !mods.ctrl && !mods.alt)
        {
            let stop = Action::Explorer(cellix_wire::explorer::Press::StopTransfer);
            return self.act_on(replica, cellix_wire::state::TREE, stop);
        }
        if question::asked(replica).is_some() || self.page.confirm.is_some() {
            return self.question_input(replica, input, measure);
        }
        if let Some(out) = self.record_key(replica, input) {
            return out;
        }
        if self.worktree.is_some() {
            return self.worktree_input(replica, input, measure);
        }
        if self.editing_runner() {
            return self.runner_input(replica, input, measure);
        }
        if self.comments.todo.is_some() {
            if self.palette.choosing_picture() {
                return self.palette_input(replica, input, measure);
            }
            return self.todo_input(replica, input, measure);
        }
        if self.comments.inspecting.is_some() {
            return self.inspect_input(replica, input);
        }
        let palette = matches!(input, Input::Key { key, mods, .. }
            if self.bindings.command(cellix_wire::key_event(*key, *mods))
                == Some(cellix_input::Command::CommandPalette));
        if palette {
            // A new command replaces the pending menu, even if its answer is still in flight.
            self.asking_reviewers = None;
            self.reviewers = None;
        }
        if (self.closing)
            .take_if(|serial| *serial <= replica.through)
            .is_none()
            && self.closing.is_some()
            && matches!(input, Input::Key { .. } | Input::Text(_))
        {
            return Vec::new();
        }
        if let Some(launch) = self.launching.as_mut() {
            if !palette && launch.hold(input) {
                return Vec::new();
            }
            self.launching = None;
        }
        if self.comments.writing.is_some() {
            if self.palette.is_open() {
                return self.palette_input(replica, input, measure);
            }
            if self.menu.is_some() {
                return self.menu_input(replica, input, measure).unwrap_or_default();
            }
            return self.comment_draft_input(replica, input, measure);
        }
        if let Some(out) = self.glance_input(replica, input, measure) {
            return out;
        }
        if let Some(out) = self.comment_shortcut(replica, input, measure) {
            return out;
        }
        if self.plan.feedback.is_some() {
            return self.plan_feedback_input(replica, input, measure);
        }
        if self.discard_prompt() {
            return self.discard_input(replica, input, measure);
        }
        if self.palette.is_open() {
            let mut out = self.palette_input(replica, input, measure);
            out.extend(self.watch(replica));
            return out;
        }
        if self.prompt.is_some() {
            let mut out = self.prompt_input(replica, input, measure);
            out.extend(self.watch(replica));
            return out;
        }
        if self.asking_reviewers.is_some() || self.reviewers.is_some() {
            if matches!(
                input,
                Input::Key { key: Key::Esc, .. }
                    | Input::Mouse {
                        kind: MouseKind::Left,
                        ..
                    }
            ) {
                self.asking_reviewers = None;
                self.reviewers = None;
            }
            return Vec::new();
        }
        if self.plan.choosing.is_some() {
            if self.menu.is_none() {
                if matches!(
                    input,
                    Input::Key { key: Key::Esc, .. }
                        | Input::Mouse {
                            kind: MouseKind::Left,
                            ..
                        }
                ) {
                    self.close_machines();
                }
                return Vec::new();
            }
            if matches!(input, Input::Key { repeat: true, .. }) {
                return Vec::new();
            }
            let out = self.menu_input(replica, input, measure).unwrap_or_default();
            if self.menu.is_none() {
                self.close_machines();
            }
            return out;
        }
        if self.menu.is_none()
            && let Some(mut out) = self.page_tools_input(replica, input, measure)
        {
            out.extend(self.watch(replica));
            return out;
        }
        if self.menu.is_none()
            && let Some(out) = self.remote_input(replica, input, measure)
        {
            return out;
        }
        // A link's menu takes every key and press while it's open.
        if let Some(mut out) = self.menu_input(replica, input, measure) {
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(out) = self.press_consent(replica, input) {
            return out;
        }
        if let Some(out) = self.press_offer(replica, input) {
            return out;
        }
        if self.opening_setup.is_some() {
            return self
                .setup_input(replica, input, measure)
                .unwrap_or_default();
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && let Some(hit) = self.hit(*x as u16, *y as u16)
            && let Some(mut out) = self.press_strip(replica, hit, measure)
        {
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Right,
            x,
            y,
            ..
        } = input
            && let Some(out) = self.tab_menu(replica, (*x, *y), measure)
        {
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Middle,
            x,
            y,
            ..
        } = input
            && let Some(hit) = self.hit(*x as u16, *y as u16)
        {
            // A middle click on a tab closes it, wherever on it.
            match hit {
                Hit::Program(id) => return self.close_program(replica, id),
                Hit::Tab(id) | Hit::Close(id) | Hit::Preview(id) | Hit::PreviewClose(id) => {
                    return self.act_on(replica, id, Action::Close);
                }
                _ => {}
            }
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && let Some(Hit::Corner(index)) = self.hit(*x as u16, *y as u16)
        {
            let mut out = self.press_corner(replica, index);
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && let Some(hit @ (Hit::SideToggle | Hit::PickTab)) = self.hit(*x as u16, *y as u16)
        {
            let mut out = if hit == Hit::PickTab {
                self.list_side_tabs(replica, *x as u16, measure);
                Vec::new()
            } else {
                self.toggle_side(replica)
            };
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && self.hit(*x as u16, *y as u16) == Some(Hit::Foot(FootItem::Change))
        {
            let mut out = (self.command(replica, cellix_input::Command::OpenDiff, measure))
                .unwrap_or_default();
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && let Some(Hit::View(index)) = self.hit(*x as u16, *y as u16)
        {
            let mut out = self.press_view(replica, index, measure);
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        // Quick Open is global, including while Search or a terminal has the keys.
        if let Input::Key { key, mods, .. } = input
            && let Some(
                command @ (cellix_input::Command::QuickOpen
                | cellix_input::Command::GoToSymbol
                | cellix_input::Command::GoToWorkspaceSymbol),
            ) = self.bindings.command(cellix_wire::key_event(*key, *mods))
            && let Some(out) = self.open_quick(replica, command)
        {
            return out;
        }
        if let Some(mut out) = self.source_input(replica, input, measure) {
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut out) = self.agent_context_input(replica, input, measure) {
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut out) = self.outline_input(replica, input) {
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut out) = self.todos_input(replica, input, measure, now) {
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut out) = self.project_input(replica, input, measure) {
            self.lay_out();
            out.extend(self.watch(replica));
            return out;
        }
        // The Settings page's, where the files stand (1.37), over Compass's if that's open
        // too; the side pane's keys and presses it leaves to the side pane.
        if let Some(mut out) = self.settings_input(replica, input, measure) {
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut out) = self.setup_input(replica, input, measure) {
            out.extend(self.watch(replica));
            return out;
        }
        // Compass's page's, while it's open: its keys never edit the file under it.
        if let Some(mut out) = self.compass_input(replica, input, measure) {
            out.extend(self.watch(replica));
            return out;
        }
        // Find's bar over Review, a task or a list, before their own input.
        if self.looked().is_some()
            && let Some(mut out) = self.find_input(replica, input, measure)
        {
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut out) = self.task_input(replica, input, measure) {
            out.extend(self.watch(replica));
            return out;
        }
        // Review's page's: the wheel over it (#134).
        if let Some(mut out) = self.review_input(replica, input) {
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(out) = self.plan_mouse(replica, input) {
            return out;
        }
        if let Some(mut out) = self.drag_tab(replica, input) {
            self.lay_out();
            self.clamp(replica);
            out.extend(self.watch(replica));
            return out;
        }
        if let Some(mut drag) = file_drag
            && let Input::Mouse {
                kind: kind @ (MouseKind::Drag | MouseKind::Up),
                x,
                y,
                ..
            } = input
        {
            let at = (*x as u16, *y as u16);
            let name = drag.path.rsplit('/').next().unwrap_or(&drag.path);
            if *kind == MouseKind::Drag {
                drag.moved |= !self.layout().tree.is_some_and(|t| t.contains(at.0, at.1));
                if drag.moved {
                    self.said = Some(match self.drop_agent(replica, at) {
                        Some(agent) => {
                            format!("Drop to give {name} to {} as context", agent.name)
                        }
                        None => "Drag the file onto an agent's tab to give it as context".into(),
                    });
                }
                self.file_drag = Some(drag);
                return Vec::new();
            }
            if drag.moved {
                self.said = None;
                let Some(agent) = self.drop_agent(replica, at) else {
                    self.said = Some(format!(
                        "{name} wasn't given to an agent: drop it on an agent's tab"
                    ));
                    return Vec::new();
                };
                if replica.minor < cellix_wire::state::DROP_FILE_SINCE {
                    self.said = Some("Update the server to drag files onto agents".into());
                    return Vec::new();
                }
                let id = agent.id;
                let words = if agent.acp {
                    format!("Added {name} to the draft for {}", agent.name)
                } else {
                    format!("Sent {name} to {} as context", agent.name)
                };
                self.side.active = Some(id);
                self.side.focused = true;
                let mut out = self.watch(replica);
                out.extend(self.program_out(id, vec![Said::Act(Action::DropFile(drag.path))]));
                self.file_drop = Some((self.serial, words));
                return out;
            }
        }
        if let Some(out) = self.ask_input(replica, input, measure) {
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && let Some(mut out) = self.press_selection_bar(replica, *x as u16, *y)
        {
            self.lay_out();
            self.clamp(replica);
            out.extend(self.watch(replica));
            return out;
        }
        // Find's bar over the side pane's program, before the program's own input.
        if self.over_output().is_some()
            && let Some(mut out) = self.find_input(replica, input, measure)
        {
            self.clamp(replica);
            out.extend(self.watch(replica));
            return out;
        }
        // The side pane's, after the question's and the palette's, before the editor's.
        if let Some(mut out) = self.side_input(replica, input, measure) {
            self.lay_out();
            self.clamp(replica);
            out.extend(self.watch(replica));
            return out;
        }
        // The Find bar's, over the file (1.33).
        if let Some(mut out) = self.find_input(replica, input, measure) {
            self.clamp(replica);
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            mods,
            ..
        } = input
            && !mods.shift
            && let Some(mut out) = (self.tick_page(replica, *x, *y as u16))
                .or_else(|| self.press_page_row(replica, *x, *y as u16))
        {
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            mods,
            ..
        } = input
            && (mods.ctrl || mods.cmd)
            && let Some(link) = self.link_at_page(*x, *y as u16)
        {
            let mut out = self.follow_page_link(replica, link, false);
            out.extend(self.watch(replica));
            return out;
        }
        if let Input::Mouse {
            kind: MouseKind::Right,
            x,
            y,
            ..
        } = input
            && (self.tree_menu(replica, (*x, *y), measure)
                || self.page_menu(replica, (*x, *y), measure)
                || self.code_menu(replica, (*x, *y), measure))
        {
            return self.watch(replica);
        }
        if let Some(mut out) = self.reader_input(replica, input) {
            out.extend(self.watch(replica));
            return out;
        }
        self.document_input(replica, input, false)
    }

    fn document_input(&mut self, replica: &mut Replica, input: &Input, names: bool) -> Vec<Out> {
        self.let_go_waiting(replica);
        if self.vim.need.is_some()
            && self.waiting.len() == 1
            && matches!(input, Input::Key { key: Key::Esc, .. })
        {
            self.cancel_vim_wait();
            return self.watch(replica);
        }
        let mut out = Vec::new();
        if self.waiting.is_empty() {
            self.blocked = false;
            out = self.take_input(replica, input, names);
        }
        // An edit where the caret's line isn't here yet waits for it, and what comes after it
        // waits behind it.
        let blocked = std::mem::take(&mut self.blocked);
        if blocked {
            self.wait_here(replica);
            self.ask_for_caret(replica);
        }
        if blocked || !self.waiting.is_empty() {
            if self.waiting.len() < WAITING_MOST {
                self.waiting.push((input.clone(), names));
            } else {
                self.said =
                    Some("The file's lines are slow to come: some keys were dropped".into());
            }
        }
        self.clamp(replica);
        out.extend(self.watch(replica));
        out
    }

    /// Takes the input that waited, in order, as far as the lines it edits are here.
    fn replay(&mut self, replica: &mut Replica) -> Vec<Out> {
        let mut out = Vec::new();
        self.let_go_waiting(replica);
        let mut rest = std::mem::take(&mut self.waiting).into_iter();
        while let Some((input, names)) = rest.next() {
            self.blocked = false;
            out.extend(self.take_input(replica, &input, names));
            if std::mem::take(&mut self.blocked) {
                self.waiting.push((input, names));
                self.waiting.extend(rest);
                self.wait_here(replica);
                self.ask_for_caret(replica);
                break;
            }
        }
        if self.waiting.is_empty() {
            self.waiting_for = None;
        }
        out
    }

    /// Drops what waited for lines of a file that has closed, left its pane or been hidden by
    /// a page since, and says so.
    fn let_go_waiting(&mut self, replica: &Replica) {
        if let Some((pane, id, label)) = &self.waiting_for
            && !self.waiting.is_empty()
        {
            let open = replica.shell.tabs.iter().any(|t| t.id == *id);
            if !open || self.focus != *pane || self.file() != Some(*id) {
                let went = if open { "left its pane" } else { "closed" };
                self.said = Some(format!(
                    "{label} {went} before its lines came: what was typed there was dropped"
                ));
                self.cancel_vim_wait();
            }
        }
    }

    /// Binds the input about to wait to the pane with the keyboard and its document.
    fn wait_here(&mut self, replica: &Replica) {
        let Some(id) = self.active() else {
            return;
        };
        let label = (replica.shell.tabs.iter())
            .find(|t| t.id == id)
            .map_or_else(|| "The file".to_string(), |t| t.label.clone());
        self.waiting_for = Some((self.focus, id, label));
    }

    /// Where input waits for the caret's line, or the selection's other end, and it isn't
    /// on its way, asks for it again, though it was asked for: it may have been let go
    /// since. Not where it's on its way, since asking again makes the answer coming an older
    /// watch's, which is dropped.
    fn ask_for_caret(&mut self, replica: &Replica) {
        if self.vim.need.is_some() || self.vim.busy() {
            return;
        }
        let Some(id) = self.active() else {
            return;
        };
        let view = self.panes[self.focus].view();
        let ends = std::iter::once(view.caret.0).chain(view.anchor.map(|a| a.0));
        let doc = replica.doc(id);
        let lacking = ends
            .filter(|line| doc.is_none_or(|d| d.line(*line).is_none()))
            .collect::<Vec<_>>();
        let refused = doc.is_some_and(|d| self.refused.contains(&(id, d.generation)));
        if lacking.is_empty()
            || refused
            || (lacking.iter()).any(|line| !doc.is_some_and(|d| d.coming(*line)))
        {
            self.watched.remove(&id);
        }
    }

    /// Input the side pane takes: Ctrl+J, which brings it with the keyboard or puts it away,
    /// as the frame route's terminal key does, and with no program yet starts a terminal
    /// there; keys while it has the keyboard; and presses,
    /// the wheel and drags over it, or on the line beside it. A press elsewhere gives the
    /// keyboard back to the editor. None for what's the editor's.
    fn side_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if let Input::Key {
            key: Key::Char('j'),
            mods,
            ..
        } = input
            && mods.ctrl
            // An agent takes it as a new line, as on frames.
            && !(self.side.focused
                && !mods.alt
                && !mods.shift
                && self.side.agent_in_front(&replica.shell.programs))
        {
            if self.side.active.is_none()
                && self.side.focused
                && (self.side.shows_ports()
                    || self.side.shows(side::Panel::Problems)
                    || self.side.shows(side::Panel::Agents)
                    || self.side.shows(side::Panel::Comments)
                    || self.visible_image().is_some())
            {
                self.side.put_away();
                return Some(Vec::new());
            }
            if replica.shell.programs.is_empty() {
                // The server starts one, as the frame route's key does; it shows when listed.
                // A command goes to the file in front, as the palette's do, and to the shell
                // where none shows: the terminal is the workspace's.
                self.side.bring();
                let command = Action::Command("toggle_terminal".into());
                return Some(self.act_on(replica, self.file().unwrap_or(SHELL), command));
            }
            if self.side.open && self.side.focused {
                self.side.put_away();
            } else if self.side.open {
                self.side.maximized = false;
                self.side.focused = true;
            } else {
                self.side.bring();
            }
            return Some(Vec::new());
        }
        // As on frames, a focus change leaves the transcript in place. A
        // narrow window will tuck it away until the keyboard returns.
        if let Input::Key { key, mods, .. } = input
            && self.bindings.command(cellix_wire::key_event(*key, *mods))
                == Some(cellix_input::Command::FocusAgent)
            && self.side.active.is_some()
        {
            self.side.maximized = false;
            self.side.focused = !self.side.focused;
            self.side.open = true;
            return Some(Vec::new());
        }
        // The palette is still reachable from a terminal, as on frames.
        if self.side.focused
            && let Input::Key { key, mods, .. } = input
            && self.bindings.command(cellix_wire::key_event(*key, *mods))
                == Some(cellix_input::Command::CommandPalette)
        {
            return self.key_command(replica, cellix_input::Command::CommandPalette);
        }
        // So are a size for its words, a layout, the file's numbered tabs and putting the
        // pane away: none of them is typed into the program.
        if self.side.focused
            && self.side.active.is_some()
            && let Input::Key { key, mods, .. } = input
            && let Some(command) = self.bindings.command(cellix_wire::key_event(*key, *mods))
        {
            use cellix_input::Command;
            match command {
                Command::ShowTab(_) => return self.key_command(replica, command),
                Command::ZoomIn
                | Command::ZoomOut
                | Command::ResetZoom
                | Command::NextLayout
                | Command::PreviousLayout
                | Command::CloseDock => return self.command(replica, command, measure),
                _ => {}
            }
        }
        // Find looks through the program with the keyboard, as on frames.
        if self.side.focused
            && self.side.active.is_some()
            && let Input::Key { key, mods, .. } = input
            && self.bindings.command(cellix_wire::key_event(*key, *mods))
                == Some(cellix_input::Command::FindInFile)
        {
            return Some(self.open_find(replica));
        }
        match input {
            Input::Mouse { kind, x, y, .. }
                if self.drag_held(replica, *kind, *x, *y) || self.drag_panel(*kind, *x, *y) =>
            {
                return Some(Vec::new());
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => {
                let at = (x.max(0.0) as u16, y.max(0.0) as u16);
                self.hold_panel(self.hit(at.0, at.1), at);
            }
            Input::Key { key: Key::Esc, .. } if self.let_go_of_tab() => return Some(Vec::new()),
            _ => {}
        }
        let area = self.layout().side;
        // The line of a pane at the left is in its last column, over what's in it.
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && area.is_some_and(|area| area.left)
            && self.hit(x.max(0.0) as u16, y.max(0.0) as u16) == Some(Hit::SideLine)
        {
            self.side.dragging = true;
            return Some(Vec::new());
        }
        if self.side.has(side::Panel::Comments)
            && !self.side.dragging
            && let Some(area) = area
            && let Some(out) = self.comments_input(replica, input, area, measure)
        {
            return Some(out);
        }
        if self.side.has(side::Panel::Agents)
            && !self.side.dragging
            && let Some(area) = area
            && let Some(out) = self.agents_input(replica, input, area)
        {
            return Some(out);
        }
        if self.side.has(side::Panel::Problems)
            && !self.side.dragging
            && let Some(area) = area
            && let Some(out) = self.problems_input(replica, input, area, measure)
        {
            return Some(out);
        }
        if self.side.has(side::Panel::Ports)
            && !self.side.dragging
            && let Some(area) = area
            && let Some(out) = self.ports_input(replica, input, area)
        {
            return Some(out);
        }
        if !self.side.dragging
            && let Some(out) = self.image_input(replica, input)
        {
            return Some(out);
        }
        match input {
            Input::Key { .. } | Input::Text(_) if self.side.focused => {
                // No typed input falls through to the document while a
                // terminal has the keyboard, even during a resize.
                Some(
                    area.map(|area| self.send_to_program(replica, input, area.body))
                        .unwrap_or_default(),
                )
            }
            Input::Mouse {
                kind, x, y, mods, ..
            } => {
                let at = (x.max(0.0) as u16, y.max(0.0) as u16);
                if self.side.dragging {
                    match kind {
                        MouseKind::Drag => {
                            let left = self.side_left();
                            self.side.drag(at, self.size, left);
                        }
                        MouseKind::Up => self.side.dragging = false,
                        _ => {}
                    }
                    return Some(Vec::new());
                }
                let on_groups = area.is_some_and(|area| !self.side.group_rects(area).is_empty());
                if on_groups && self.cut_mouse(*kind, at) {
                    return Some(Vec::new());
                }
                if matches!(kind, MouseKind::Left | MouseKind::Right)
                    && self.hit(at.0, at.1).is_none()
                {
                    self.focus_group_at(replica, at);
                }
                let area = self.layout().side?;
                let over_body = area.body.contains(at.0, at.1);
                match kind {
                    // What the output names there opens, as a Ctrl+press on frames does, even
                    // in a program that takes the mouse.
                    MouseKind::Left if over_body && (mods.ctrl || mods.cmd) => {
                        Some(match self.named_at(replica, *x, *y) {
                            Some(named) => self.open_from(replica, named),
                            None => Vec::new(),
                        })
                    }
                    // On what the output names, its menu, as a secondary press on frames.
                    MouseKind::Right
                        if over_body && self.open_link_menu(replica, (*x, *y), measure) =>
                    {
                        Some(Vec::new())
                    }
                    MouseKind::Left => match self.hit(at.0, at.1) {
                        Some(Hit::Browsing) => {
                            let line = replica.browsing.as_ref();
                            let tail = line.map_or(0, |line| line.emulating);
                            let area = self.hit_cell(*x as u16, *y as u16).map(|(area, _)| area);
                            let clear = tail > 0
                                && area
                                    .is_some_and(|a| *x as u16 >= a.right().saturating_sub(tail));
                            Some(self.act_on(replica, SHELL, Action::Browsing { clear }))
                        }
                        Some(Hit::MaximizeSide) => {
                            self.side.maximized = !self.side.maximized;
                            self.side.focused = true;
                            Some(Vec::new())
                        }
                        Some(Hit::SideLine) => {
                            self.side.dragging = true;
                            Some(Vec::new())
                        }
                        Some(Hit::ZoomSplit) => {
                            self.group_command(replica, cellix_input::Command::ZoomSplit)
                        }
                        Some(Hit::AgentsHeader(press)) => {
                            Some(self.press_agents_header(replica, press, measure))
                        }
                        Some(Hit::Program(id)) => {
                            // A second press soon after maximizes the pane, or restores it.
                            if self.count_press(at) == 2 && self.side.active == Some(id) {
                                self.side.maximized = !self.side.maximized;
                            }
                            self.side.remember(&replica.shell.programs);
                            self.side.active = Some(id);
                            self.side.focused = true;
                            self.side.held = Some((id, crate::tab_drag::Held::new(at)));
                            Some(Vec::new())
                        }
                        // The air beside a program's first and last column is its too: a
                        // selection from a line's start is often begun there.
                        _ if over_body || (!on_groups && area.beside_body(at)) => {
                            self.side.focused = true;
                            Some(self.send_to_program(replica, input, area.body))
                        }
                        _ => {
                            self.side.focused = false;
                            None
                        }
                    },
                    // Every tab stands in the row, so there's nothing to turn.
                    MouseKind::ScrollDown | MouseKind::ScrollUp
                        if area.tabs.contains(at.0, at.1) =>
                    {
                        Some(Vec::new())
                    }
                    MouseKind::Move => None,
                    MouseKind::Drag | MouseKind::Up if self.side.focused => {
                        Some(self.send_to_program(replica, input, area.body))
                    }
                    _ if over_body => Some(self.send_to_program(replica, input, area.body)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Input for the program in front of the side pane, shown in `body`.
    fn send_to_program(&mut self, replica: &mut Replica, input: &Input, body: Rect) -> Vec<Out> {
        if let Some(out) = self.press_stopped(replica, input) {
            return out;
        }
        let active = self.side.active;
        let document = self.active();
        let Some(part) = self.programs.iter_mut().find(|p| Some(p.id) == active) else {
            return Vec::new();
        };
        let id = part.id;
        if let Some(result) = part.conversation.card.get_mut().input(input, self.input_at) {
            return match result {
                Ok(Some(action)) => self.act_on(replica, id, action),
                Ok(None) => Vec::new(),
                Err(why) => {
                    self.said = Some(why);
                    Vec::new()
                }
            };
        }
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && let Some(result) = part
                .conversation
                .review
                .get_mut()
                .press(*x as u16, *y as u16, self.input_at)
                .or_else(|| {
                    part.conversation.press(
                        *x as u16,
                        *y as u16,
                        replica.shell.tabs.iter().find(|t| Some(t.id) == document),
                    )
                })
        {
            return match result {
                Ok(action) => self.act_on(replica, id, action),
                Err(why) => {
                    self.said = Some(why.into());
                    Vec::new()
                }
            };
        }
        let cells = self.program_cells(replica, id, body);
        let mut input = input.clone();
        if let Input::Mouse { x, y, .. } = &mut input {
            (*x, *y) = self.program_point(replica, (id, body), (*x, *y));
        }
        let Some(part) = self.programs.iter_mut().find(|p| p.id == id) else {
            return Vec::new();
        };
        let said = part.input(replica, &input, cells);
        self.program_out(id, said)
    }

    fn break_typing(&mut self, input: &Input) {
        if !matches!(input,Input::Key{key:Key::Char(_),mods,..} if !mods.ctrl && !mods.cmd)
            && !matches!(
                input,
                Input::Mouse {
                    kind: MouseKind::Move | MouseKind::Up,
                    ..
                }
            )
        {
            self.last_typed = None;
        }
    }

    fn take_input(&mut self, replica: &mut Replica, input: &Input, names: bool) -> Vec<Out> {
        // Waiting input can be replayed as a batch after its lines arrive.
        self.break_typing(input);
        if self.vim.busy() {
            self.blocked = true;
            return Vec::new();
        }
        // In Vim, let the list take its own keys before the parser. Only
        // passthrough keys, including Insert typing, reach the caret handlers.
        let vim_key = self.vim.enabled() && matches!(input, Input::Key { .. });
        if vim_key
            && let Some(out) = self
                .suggest_input(replica, input)
                .or_else(|| self.vim_input(replica, input))
        {
            return out;
        }
        if let Some(out) = self.caret_input(replica, input) {
            return out;
        }
        if !vim_key && let Some(out) = self.suggest_input(replica, input) {
            return out;
        }
        let mut out = match input {
            // A line end in a file name is part of the name even
            // when the document uses another line ending.
            Input::Text(text) if names && !self.page_marks(replica) => {
                self.edit(replica, false, |_, from, to| Some((from, to, text.clone())))
            }
            Input::Text(text) => self.type_text(replica, text, false),
            Input::Key { key, mods, .. } => self.key(replica, *key, *mods),
            Input::Mouse {
                kind,
                x,
                y,
                steps,
                mods,
            } => self.mouse(replica, *kind, (*x, *y), *steps, *mods),
        };
        let copied = out.iter().rev().find_map(|o| match o {
            Out::Clipboard(text) => Some(text),
            _ => None,
        });
        if let Some(text) = copied.filter(|t| t.len() <= cellix_wire::git::MOST_COPIED) {
            self.copied = Some(text.clone());
        }
        // Input that waits for lines is followed once it's taken.
        if !self.blocked {
            out.extend(self.follow_typing(replica, input));
            out.extend(self.follow_call(replica, input));
        }
        out
    }

    /// Input while the workspace asks its question: it takes every key and press, as a frame
    /// window's dialog does, and a pointer's move lights its buttons.
    fn question_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let screen = self.question_screen(replica, Rect::new(0, 0, self.size.0, self.size.1));
        let local = question::asked(replica).is_none();
        let Some(question) =
            question::asked(replica).or_else(|| self.page.confirm.as_ref().map(|(q, _)| q))
        else {
            return Vec::new();
        };
        let comment = !local && replica.questions.is_empty();
        let answer = match input {
            Input::Key {
                key: Key::Char(_),
                mods,
                ..
            } if mods.ctrl || mods.alt || mods.cmd => None,
            Input::Key { key, .. } => self.asking.key(measure, question, comment, screen, *key),
            // A letter typed is a key to the question.
            Input::Text(text) => match text.chars().collect::<Vec<_>>()[..] {
                [c] => self
                    .asking
                    .key(measure, question, comment, screen, Key::Char(c)),
                _ => None,
            },
            Input::Mouse { kind, x, y, .. } => match kind {
                MouseKind::Move => {
                    self.hover = Some((x.max(0.0) as u16, y.max(0.0) as u16));
                    self.pointer = (*x, *y);
                    None
                }
                MouseKind::Left => self.asking.press(measure, question, screen, (*x, *y)),
                _ => None,
            },
        };
        match answer {
            Some((_, index)) if local => {
                let (_, target) = self.page.confirm.take().expect("local question");
                self.asking = Asking::default();
                if index == 0 {
                    self.pick_page(replica, target, measure, true)
                } else {
                    Vec::new()
                }
            }
            // Read now: how long the question had stood, for a server that times it (1.35).
            Some((id, index)) if replica.minor >= ANSWER_SEEN_MINOR => {
                // One that can't be taken back, too soon: dimmed, and not sent.
                let ms = self.asking.stood(self.input_at);
                if self.asking.too_soon(replica, index, ms) {
                    return Vec::new();
                }
                let index = index as u32;
                self.act_on(replica, id, Action::AnswerSeen { index, ms })
            }
            Some((id, index)) => self.act_on(replica, id, Action::Answer(index as u32)),
            None => Vec::new(),
        }
    }

    fn key(&mut self, replica: &mut Replica, key: Key, mods: Mods) -> Vec<Out> {
        // Jupyter's Ctrl+Enter, before any binding, as on frames.
        if key == Key::Enter && mods.ctrl && self.in_notebook(replica) {
            let run = cellix_input::Command::RunCell;
            return (self.notebook_command(replica, run, false)).unwrap_or_default();
        }
        // Cmd+Left, which the client reads as the start of the line (`KeyEvent::with_command`):
        // before its indent, where Home stops at that first.
        if key == Key::Left && mods.cmd && !mods.ctrl && !mods.alt && self.file().is_some() {
            let start = cellix_input::Direction::LineColumnZero;
            let go = cellix_input::Command::Move(start, mods.shift);
            if let Some(out) = self.key_command(replica, go) {
                return out;
            }
        }
        let (key, mods) = match key {
            Key::Left if mods.cmd && !mods.ctrl && !mods.alt => {
                (Key::Home, Mods { cmd: false, ..mods })
            }
            key => (key, mods),
        };
        // What a shortcut does is the view's bindings' say (1.38), as the frame App reads
        // its keys: the person's first, then cellix-input's defaults unless they replaced them.
        if mods.ctrl || mods.cmd || mods.alt || matches!(key, Key::F(_)) {
            let event = cellix_wire::key_event(key, mods);
            if let Some(command) = self.bindings.command(event) {
                if let Some(out) = self.key_command(replica, command) {
                    return out;
                }
                // What waits for 0.41 says so rather than do nothing (#192).
                if let Some(name) = not_yet(command) {
                    self.said = Some(format!("{name} isn't in this window yet"));
                    return Vec::new();
                }
            }
        }
        // A letter with Alt that no shortcut has types nothing, as on frames.
        let alone = mods.alt && matches!(key, Key::Char(_));
        if mods.ctrl || mods.cmd || alone || self.file().is_none() {
            return Vec::new();
        }
        if let Some(out) = self.page_key(replica, key, mods.shift) {
            return out;
        }
        match key {
            Key::Char(c) => self.type_char(replica, c),
            Key::Enter => self.newline(replica),
            Key::BackTab => {
                let outdent = cellix_input::Command::Outdent;
                self.edit_command(replica, outdent).unwrap_or_default()
            }
            Key::Tab => {
                let unit = self.level(replica).unit();
                self.type_text(replica, &unit, false)
            }
            Key::Backspace => self.delete(replica, false),
            Key::Delete => self.delete(replica, true),
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End => {
                match self.file().map(|id| self.shown(replica, id)) {
                    Some(Some(doc)) if doc.known && self.panes[self.focus].can_step(&doc, key) => {
                        self.panes[self.focus].step(&doc, key, mods.shift);
                    }
                    // A line it measures isn't here: it waits for it, and typing behind it.
                    Some(_) => self.blocked = true,
                    None => {}
                }
                Vec::new()
            }
            Key::PageDown | Key::PageUp => {
                match self.file().map(|id| self.shown(replica, id)) {
                    Some(Some(doc)) if doc.known => {
                        self.panes[self.focus].leap(&doc, key == Key::PageDown, mods.shift);
                    }
                    Some(_) => self.blocked = true,
                    None => {}
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// A command a key is bound to, done here or sent as the palette sends it; None for one
    /// a state window doesn't do, so the key goes on as it is.
    fn key_command(
        &mut self,
        replica: &mut Replica,
        command: cellix_input::Command,
    ) -> Option<Vec<Out>> {
        use cellix_input::Command;
        let on_file = matches!(
            command,
            Command::FindInFile
                | Command::Complete
                | Command::Save
                | Command::CloseTab
                | Command::Copy
                | Command::AddComment
                | Command::AskAgent
                | Command::GoToLine
                | Command::NextProblem
                | Command::PreviousProblem
                | Command::Move(..)
        );
        if command == Command::FindInFile && self.looks_at().is_some() {
            return Some(self.open_find(replica));
        }
        if on_file && let Some(out) = self.kept_from_file(replica, command) {
            return Some(out);
        }
        if let Some(out) = self.preview_command(replica, command) {
            return Some(out);
        }
        if let Some(out) = self.notebook_command(replica, command, false) {
            return Some(out);
        }
        if editing::edits(command) {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            if let Some(out) = self.edit_command(replica, command) {
                return Some(out);
            }
        }
        if command == Command::ShowBrowser {
            return self.show_browser(replica);
        }
        if command == Command::TogglePanel {
            return Some(self.toggle_side(replica));
        }
        Some(match command {
            Command::ToggleSidebar | Command::ListAgents => {
                return self.run_command(replica, command);
            }
            Command::QuickOpen | Command::GoToSymbol | Command::GoToWorkspaceSymbol => {
                return self.open_quick(replica, command);
            }
            Command::GoBack | Command::GoForward => {
                self.travel(replica, command == Command::GoBack);
                Vec::new()
            }
            Command::CommandPalette => {
                self.open_commands(replica);
                Vec::new()
            }
            Command::FindInFile => self.open_find(replica),
            // Complete, as on frames.
            Command::Complete => self.ask_suggestions(replica, true),
            Command::Save => self.act(replica, Action::Save),
            Command::CloseTab => match self.file() {
                Some(id) => self.close_file(replica, id),
                None => Vec::new(),
            },
            Command::Copy => self.copy(replica).into_iter().collect(),
            Command::GoToDefinition if replica.minor < cellix_wire::state::DEFINITION_SINCE => {
                self.said = Some("Update the server to use Go to Definition".into());
                Vec::new()
            }
            Command::NextProblem | Command::PreviousProblem
                if replica.minor >= cellix_wire::state::STEP_PROBLEM_SINCE =>
            {
                self.walk_problems(replica, command == Command::NextProblem)
            }
            Command::GoToLine => {
                self.prompt = Some((go_to_line::Prompt::Line, Default::default()));
                Vec::new()
            }
            Command::Format(format) if let Some(out) = self.page_format(replica, format) => out,
            Command::Move(..) if let Some(out) = self.page_command(replica, command) => out,
            // By word and to the ends, as the frame editor's: the window holds the lines.
            Command::Move(
                direction @ (cellix_input::Direction::WordLeft
                | cellix_input::Direction::WordRight
                | cellix_input::Direction::Top
                | cellix_input::Direction::Bottom
                | cellix_input::Direction::LineColumnZero
                | cellix_input::Direction::LineEnd),
                extend,
            ) => {
                self.move_far(replica, direction, extend);
                Vec::new()
            }
            Command::ShowTab(n) => {
                // The side pane's while it has the keyboard, as on frames.
                if self.side.open && self.side.focused {
                    self.show_side_tab(replica, n);
                    return Some(Vec::new());
                }
                if self.show_task_tab(n).is_some() {
                    return Some(Vec::new());
                }
                if let Some(id) = self.chrome.nth(n) {
                    self.pick(Some(id));
                }
                Vec::new()
            }
            _ => self.run_command(replica, command)?,
        })
    }

    /// Does `command` as this window does it: as its key where it has one (Enter for a new
    /// line, End for the line's end), and otherwise as a key bound to it or the palette would.
    /// None where the window has no way to: the App suite's state route runs a test's
    /// `app.run` here, so a command the window lacks fails as the gap it is (#134).
    pub fn command(
        &mut self,
        replica: &mut Replica,
        command: cellix_input::Command,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        use cellix_input::{Command, Direction};
        if let Some(out) = self.chart_command(replica, command, measure) {
            return Some(out);
        }
        self.last_typed = None;
        if self.prompt.is_none()
            && self.worktree.is_none()
            && !self.editing_runner()
            && self.comments.todo.is_none()
            && self.comments.writing.is_none()
            && let Some(out) = self.card_copy(replica, command, measure)
        {
            return Some(out);
        }
        let key = match command {
            Command::Newline => Some((Key::Enter, false)),
            Command::DeleteBackward => Some((Key::Backspace, false)),
            Command::DeleteForward => Some((Key::Delete, false)),
            Command::Indent => Some((Key::Tab, false)),
            Command::Move(direction, extend) => match direction {
                Direction::Left => Some((Key::Left, extend)),
                Direction::Right => Some((Key::Right, extend)),
                Direction::Up => Some((Key::Up, extend)),
                Direction::Down => Some((Key::Down, extend)),
                Direction::LineStart => Some((Key::Home, extend)),
                Direction::LineEnd => Some((Key::End, extend)),
                Direction::PageUp => Some((Key::PageUp, extend)),
                Direction::PageDown => Some((Key::PageDown, extend)),
                _ => None,
            },
            _ => None,
        };
        if let Some((key, shift)) = key {
            let mods = Mods {
                shift,
                ..Mods::default()
            };
            let input = Input::Key {
                key,
                mods,
                repeat: false,
            };
            return Some(self.input(replica, &input, measure));
        }
        if let Some((_, field)) = &mut self.prompt {
            if question::asked(replica).is_some() {
                return Some(Vec::new());
            }
            if matches!(command, Command::Cut | Command::Copy) {
                let text = field.selected().map(str::to_owned);
                if command == Command::Cut {
                    field.delete_selection();
                }
                return Some(text.into_iter().map(Out::Clipboard).collect());
            }
            field.run(command);
            return Some(Vec::new());
        }
        if self.worktree.is_some() {
            return Some(if question::asked(replica).is_some() {
                Vec::new()
            } else {
                self.worktree_command(command)
            });
        }
        if self.editing_runner() {
            return Some(if question::asked(replica).is_some() {
                Vec::new()
            } else {
                self.runner_command(command)
            });
        }
        if self.comments.todo.is_some() {
            return Some(self.todo_command(command, measure));
        }
        if self.comments.writing.is_some() {
            if self.menu.is_some()
                || self.palette.is_open()
                || self.comments.emoji.is_some()
                || question::asked(replica).is_some()
            {
                return Some(Vec::new());
            }
            return Some(self.draft_command(command));
        }
        if self.source.view.focused && question::asked(replica).is_none() {
            let field = &mut self.source.view.message;
            if matches!(command, Command::Cut | Command::Copy) {
                let text = field.selected().map(str::to_owned);
                if command == Command::Cut {
                    field.delete_selection();
                }
                return Some(text.into_iter().map(Out::Clipboard).collect());
            }
            if field.run(command) {
                return Some(Vec::new());
            }
        }
        // Direct commands can switch tabs just like a bound key. Subscribe
        // now so the next command can use the newly visible document.
        let before = self.in_view(replica);
        let mut out = self.key_command(replica, command)?;
        self.keep_in_view(&before, replica);
        out.extend(self.watch(replica));
        Some(out)
    }

    /// The text selected in the pane with the keys, where the window holds all of it.
    pub fn selected_text(&self, replica: &Replica) -> Option<String> {
        if self.source.view.focused {
            return self.source.view.message.selected().map(str::to_owned);
        }
        let id = self.active()?;
        let doc = self.shown(replica, id)?;
        let pane = &self.panes[self.focus];
        if pane.additional.is_empty() {
            let (from, to) = pane.selection()?;
            return Self::text_of(&doc, from, to);
        }
        let mut ranges = pane.additional.clone();
        ranges.extend(pane.selection());
        ranges.sort_unstable();
        let parts: Vec<_> = ranges
            .into_iter()
            .filter(|(a, b)| a != b)
            .map(|(from, to)| Self::text_of(&doc, from, to))
            .collect::<Option<_>>()?;
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn total(&self, replica: &Replica, pane: usize) -> u32 {
        (self.panes[pane].doc)
            .and_then(|id| replica.doc(id))
            .map_or(1, |d| d.head.lines)
    }

    fn mouse(
        &mut self,
        replica: &mut Replica,
        kind: MouseKind,
        (x, y): (f32, f32),
        steps: u8,
        mods: Mods,
    ) -> Vec<Out> {
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        if self.over().is_some() {
            // A drag begun on the file ends with it, and nothing lands on what's hidden.
            self.scrolling = None;
            let panes = Self::compass_area(&self.layout());
            if kind != MouseKind::Move && panes.is_some_and(|a| a.contains(at.0, at.1)) {
                return Vec::new();
            }
        }
        match kind {
            MouseKind::ScrollDown | MouseKind::ScrollUp
                if self.layout().tabs.contains(at.0, at.1) =>
            {
                // The wheel over the tab row turns the strip, as every window's does.
                let active = self.active();
                (self.chrome).turn(replica, kind == MouseKind::ScrollDown, active);
                Vec::new()
            }
            MouseKind::ScrollDown | MouseKind::ScrollUp
                if self.layout().tree.is_some_and(|t| t.contains(at.0, at.1)) =>
            {
                let rows = 3 * isize::from(steps.max(1));
                let by = if kind == MouseKind::ScrollUp {
                    -rows
                } else {
                    rows
                };
                self.tree.scroll(replica, by);
                Vec::new()
            }
            MouseKind::Move => {
                self.hover = Some(at);
                self.pointer = (x, y);
                Vec::new()
            }
            // Turned with Ctrl held, the wheel zooms the file, as in VS Code and a browser.
            MouseKind::ScrollDown | MouseKind::ScrollUp if mods.ctrl => {
                let command = if kind == MouseKind::ScrollUp {
                    cellix_input::Command::ZoomIn
                } else {
                    cellix_input::Command::ZoomOut
                };
                self.zoom(replica, command);
                Vec::new()
            }
            MouseKind::ScrollDown | MouseKind::ScrollUp => {
                let pane = (self.panes.iter())
                    .position(|p| p.area().contains(at.0, at.1))
                    .unwrap_or(self.focus);
                let page = self.panes[pane]
                    .doc
                    .and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id))
                    .is_some_and(|tab| cellix_core::opens_as_page(std::path::Path::new(&tab.path)));
                let down = kind == MouseKind::ScrollDown;
                let rows = if page {
                    self.wheel.batch(down, self.wheel_at, steps) as i64
                } else {
                    3 * i64::from(steps.max(1))
                };
                let lines = if down { rows } else { -rows };
                if !self.scroll_page(pane, lines) {
                    let total = self.total(replica, pane);
                    self.panes[pane].scroll(total, lines);
                }
                Vec::new()
            }
            // The scrollbar's, as the frame route's: the pane scrolls, and the drag that
            // follows is the scrollbar's until the button comes up.
            MouseKind::Left if let Some(pane) = self.scrollbar_at(at.0, at.1) => {
                self.scrolling = Some(pane);
                self.scroll_to_row(replica, pane, at.1);
                Vec::new()
            }
            MouseKind::Drag if let Some(pane) = self.scrolling => {
                self.scroll_to_row(replica, pane, at.1);
                Vec::new()
            }
            MouseKind::Up => {
                self.scrolling = None;
                Vec::new()
            }
            MouseKind::Left => match self.hit_at(x, at.1) {
                Some(Hit::Tab(id)) => {
                    self.pick(Some(id));
                    self.tab_held = Some((id, crate::tab_drag::Held::new(at)));
                    if self.count_press(at) == 2 {
                        self.maximize_editor();
                    }
                    Vec::new()
                }
                Some(Hit::Close(id)) => self.close_file(replica, id),
                Some(Hit::Start(what)) => self.press_start(replica, what),
                Some(Hit::Timeline(spot)) => self.press_timeline(replica, spot),
                Some(Hit::Entry(row)) => {
                    match self.tree.press(replica, row, (mods.ctrl, mods.shift)) {
                        // The file comes in front of Compass's page or Review's, which closes.
                        Some(Pressed::File(path)) => {
                            self.file_drag = Some(FileDrag {
                                path: path.clone(),
                                moved: false,
                            });
                            let mut out = self.close_compass(replica);
                            out.extend(self.close_setup(replica));
                            out.extend(self.close_review(replica));
                            out.extend(self.open(replica, path));
                            out
                        }
                        _ => Vec::new(),
                    }
                }
                // The foot's, which its client didn't take first (#153).
                Some(Hit::Foot(item)) => self.press_foot(replica, item),
                Some(Hit::Zoom) => {
                    self.show_zoom_menu(replica);
                    Vec::new()
                }
                // Compass's own, which `compass_input` took first.
                Some(
                    Hit::CompassButton | Hit::CompassTab | Hit::CompassClose | Hit::Compass(_),
                ) => Vec::new(),
                // A second press soon after selects the word, a third the line, as on frames.
                Some(Hit::Text { pane, line, column }) => {
                    self.focus = pane;
                    let count = if mods.shift { 1 } else { self.count_press(at) };
                    if !self.on_page(pane)
                        && let Some(header) = self.panes[pane].fold_spot(x, at.1)
                    {
                        // A second press soon after is the same chevron's, and folds again.
                        self.toggle_fold(replica, pane, header);
                        return Vec::new();
                    }
                    if !self.on_page(pane)
                        && let Some(header) = self.panes[pane].pin_at(at.1)
                    {
                        if let Some(doc) = self.panes[pane].doc.and_then(|d| self.shown(replica, d))
                        {
                            self.panes[pane].jump_to_pin(&doc, header);
                        }
                        return Vec::new();
                    }
                    self.holding.from = Some(pane);
                    match count {
                        2 => self.select_word(replica, pane, (line, column)),
                        3 => self.select_line(replica, pane, line),
                        _ => self.panes[pane].place((line, column), mods.shift),
                    }
                    Vec::new()
                }
                // The side pane's own, which `side_input` took first, and the bar's, which
                // `find_input` did.
                Some(
                    Hit::View(_)
                    | Hit::Program(_)
                    | Hit::MaximizeSide
                    | Hit::Browsing
                    | Hit::SideToggle
                    | Hit::PickTab
                    | Hit::Corner(_)
                    | Hit::StartProgram
                    | Hit::CloseProgram(_)
                    | Hit::StartIn(_)
                    | Hit::ZoomSplit
                    | Hit::AgentsHeader(_)
                    | Hit::MoreTabs(_)
                    | Hit::Agents
                    | Hit::AgentsClose
                    | Hit::Ports
                    | Hit::PortsClose
                    | Hit::Problems
                    | Hit::ProblemsClose
                    | Hit::TaskTab
                    | Hit::TaskClose
                    | Hit::Comments
                    | Hit::CommentsClose
                    | Hit::Preview(_)
                    | Hit::PreviewClose(_)
                    | Hit::SideLine
                    | Hit::Find
                    | Hit::Suggest
                    | Hit::Setup
                    | Hit::Settings,
                )
                | None => Vec::new(),
            },
            MouseKind::Drag => {
                if let Some(Hit::Text { pane, line, column }) = self.hit_at(x, at.1)
                    && pane == self.focus
                {
                    self.panes[pane].place((line, column), true);
                    self.selection_bar.dragging = true;
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// The selection's text for the clipboard, or, where lines of it aren't held, nothing
    /// until they come: what's on the clipboard stays until then.
    fn copy(&mut self, replica: &Replica) -> Option<Out> {
        let id = self.file()?;
        let doc = self.shown(replica, id)?;
        let (from, to) = self.panes[self.focus].selection()?;
        if let Some(text) = Self::text_of(&doc, from, to) {
            self.done_copying();
            self.vim.register.clone_from(&text);
            self.palette.copied_line = text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default()
                .into();
            return Some(Out::Clipboard(text));
        }
        self.done_copying();
        self.copying = Some(Copying {
            id,
            revision: doc.head.revision,
            from,
            to,
        });
        None
    }

    /// Puts `text` in the file, pasted or typed, each line ending as the file's own do, whichever
    /// way it came.
    fn type_text(&mut self, replica: &Replica, text: &str, typed: bool) -> Vec<Out> {
        let text = cellix_core::line_end::plain(text);
        // A page types it: its caret may stand before a mark it hides, and it may be tracking.
        if self.page_in_use(replica).is_some() {
            let what = match text.as_ref() {
                "" => Insert::Nothing,
                text => Insert::Words(text.to_string()),
            };
            return self
                .page_edit(replica, typed, |page, area| page.insert(what, area))
                .unwrap_or_default();
        }
        self.edit(replica, typed, |doc, from, to| {
            let text = cellix_core::line_end::ending(&text, doc.line_end());
            Some((from, to, text))
        })
    }

    fn delete(&mut self, replica: &Replica, forward: bool) -> Vec<Out> {
        self.edit(replica, false, |doc, from, to| {
            if from < to {
                return Some((from, to, String::new()));
            }
            if !forward && let Some((start, end)) = typing::empty_pair(doc, from) {
                return Some((start, end, String::new()));
            }
            let (line, column) = doc.position_of(from)?;
            if forward {
                let len = doc.line(line)?.chars().count();
                let next = if column < len {
                    doc.byte_at(line, column + 1)?
                } else {
                    doc.line_start(line + 1)?
                };
                (next > from).then(|| (from, next, String::new()))
            } else {
                let before = if column > 0 {
                    doc.byte_at(line, column - 1)?
                } else if line > 0 {
                    let above = doc.line(line - 1)?.chars().count();
                    doc.byte_at(line - 1, above)?
                } else {
                    return None;
                };
                Some((before, from, String::new()))
            }
        })
    }

    /// Makes an edit of the shown text at the focused pane's selection, shows it at once and
    /// sends it.
    fn edit(
        &mut self,
        replica: &Replica,
        typed: bool,
        make: impl FnOnce(&Doc, u64, u64) -> Option<(u64, u64, String)>,
    ) -> Vec<Out> {
        self.edit_placing(replica, typed, |doc, from, to| {
            make(doc, from, to).map(|(at, end, insert)| {
                let caret = insert.len();
                (at, end, insert, caret..caret)
            })
        })
    }

    /// As `edit`, with the selection put at the bytes `select` of what was put in, its caret
    /// at the end, rather than the caret after it.
    fn edit_placing(
        &mut self,
        replica: &Replica,
        typed: bool,
        make: impl FnOnce(&Doc, u64, u64) -> Option<(u64, u64, String, Range<usize>)>,
    ) -> Vec<Out> {
        let Some(id) = self.file() else {
            return Vec::new();
        };
        let Some(doc) = self.shown(replica, id) else {
            self.blocked = true;
            return Vec::new();
        };
        let Some((from, to)) = self.panes[self.focus].range(&doc) else {
            // The document's head or a line of the selection isn't here yet: the input
            // waits for it.
            self.blocked = true;
            return Vec::new();
        };
        let Some((at, end, insert, select)) = make(&doc, from, to) else {
            return Vec::new();
        };
        // Refused here, or it would show for as long as the server takes to say so.
        if self.read_only(replica, id) {
            self.said = Some("This page is read only here".into());
            return Vec::new();
        }
        let revision = replica.doc(id).map_or(0, |d| d.head.revision);
        self.serial += 1;
        self.prediction.push(Pending {
            serial: self.serial,
            id,
            at,
            remove: end - at,
            insert: insert.clone(),
        });
        // The caret goes where the edit puts it, after what was put in unless it says.
        if let Some(shown) = self.shown(replica, id)
            && let Some(caret) = shown.position_of(at + select.end as u64)
        {
            self.panes[self.focus].after_edit(caret);
            if let Some(anchor) = (select.start != select.end)
                .then(|| shown.position_of(at + select.start as u64))
                .flatten()
            {
                self.panes[self.focus].place(anchor, false);
                self.panes[self.focus].place(caret, true);
            }
        }
        let remove = end - at;
        let action = if self.page_marks(replica) {
            self.last_typed = None;
            Action::Marked { at, remove, insert }
        } else if typed
            && replica.minor >= cellix_wire::state::TYPING_SINCE
            && insert.chars().count() == 1
            && !insert.contains([' ', '\n', '\r'])
        {
            let after = self.last_typed.replace(self.serial);
            Action::Typed {
                at,
                remove,
                insert,
                after,
            }
        } else {
            self.last_typed = None;
            Action::Edit { at, remove, insert }
        };
        vec![self.send(id, revision, action)]
    }

    /// Nothing stands where it was seen, so what was being dragged goes nowhere.
    pub fn let_go_of_drags(&mut self) {
        let file = self.tab_held.take().is_some_and(|(_, held)| held.moving);
        let tab = self.let_go_of_tab() || file;
        if self.file_drag.take().is_some_and(|drag| drag.moved) || tab {
            self.said = Some("The window changed size: drag it again".into());
        }
    }

    fn drop_agent<'r>(
        &self,
        replica: &'r Replica,
        (x, y): (u16, u16),
    ) -> Option<&'r cellix_wire::state::ProgramTab> {
        let id = match self.hit(x, y) {
            Some(Hit::Program(id)) => id,
            _ if self.layout().side?.body.contains(x, y) => self.side.active?,
            _ => return None,
        };
        replica
            .shell
            .programs
            .iter()
            .find(|p| p.id == id && !p.shell && !p.browser && !p.task && !p.exited)
    }

    /// Puts a file in front: at once where a tab has it, or once the server has opened it.
    fn open(&mut self, replica: &Replica, path: String) -> Vec<Out> {
        // A drawer over the file would cover what it just opened.
        if std::mem::take(&mut self.sidebar_drawer) {
            self.lay_out();
        }
        if let Some(tab) = replica.shell.tabs.iter().find(|t| t.path == path) {
            self.pick(Some(tab.id));
            return Vec::new();
        }
        let out = self.act_on(replica, SHELL, Action::Open(path.clone()));
        self.opening = Some((self.serial, path));
        out
    }

    /// What the side pane's program shows at `(x, y)`, for a Ctrl or Cmd press there.
    fn named_at(&self, replica: &Replica, x: f32, y: f32) -> Option<Named> {
        let body = self.layout().side?.body;
        let part = (self.programs.iter()).find(|p| Some(p.id) == self.side.active)?;
        if !body.contains(x.max(0.0) as u16, y.max(0.0) as u16) {
            return None;
        }
        let (x, y) = self.program_point(replica, (part.id, body), (x, y));
        part.named_at(replica, self.program_cells(replica, part.id, body), x, y)
    }

    /// Opens what a program's output names. A server from 1.33 reads a file from the
    /// program's folders and says which document it opened, to put in front at the line; an
    /// older one opens a file from the workspace's folder, at its top, and no web address.
    fn open_from(&mut self, replica: &Replica, named: Named) -> Vec<Out> {
        let Some(program) = self.side.active else {
            return Vec::new();
        };
        if replica.minor >= OPEN_FROM_MINOR {
            let (name, line) = match named {
                Named::Web(address) => (address, None),
                Named::File(file, line) => (file, line),
            };
            return self.act_on(replica, program, Action::OpenFrom { name, line });
        }
        match named {
            Named::File(file, _) => {
                self.side.focused = false;
                self.open(replica, file)
            }
            Named::Web(_) => {
                self.said = Some("This server can't open links from here".into());
                Vec::new()
            }
        }
    }

    /// Once the shell lists the document or program the server opened,
    /// bring it forward with the keyboard and go to the requested line.
    fn go(&mut self, replica: &Replica) {
        let Some((id, line)) = self.going else {
            return;
        };
        if self.open_image(replica, id) {
            self.going = None;
            self.opening = None;
            return;
        }
        if let Some(program) = replica.shell.programs.iter().find(|p| p.id == id) {
            self.going = None;
            self.opening = None;
            self.side.bring();
            self.leaving_agents = self.side.has(side::Panel::Agents);
            // The output of a build is watched while the editor keeps the keys.
            self.side.focused = !program.task || self.side_covers();
            self.side.active = Some(id);
            // The first time something starts, how the two sides work together, its key first:
            // where there's little room, what's cut is the name and not the key.
            if !program.task
                && !program.browser
                && self.said.is_none()
                && !std::mem::replace(&mut self.explained, true)
                && let Some(key) =
                    self.bindings
                        .hint(cellix_input::Command::FocusAgent, "Ctrl+`", false)
            {
                // With the branch it works on, which its tab may have no room for.
                let name = match program.whole.starts_with(&program.name) {
                    true => &program.whole,
                    false => &program.name,
                };
                self.said = Some(format!("{key} back to the file · typing goes to {name}"));
            }
            return;
        }
        if !replica.shell.tabs.iter().any(|t| t.id == id) {
            return;
        }
        self.going = None;
        self.opening = None;
        if std::mem::take(&mut self.brought) {
            // It comes out from behind the pane given the window.
            self.side.maximized = false;
        } else {
            self.side.focused = false;
        }
        self.task_behind();
        self.set_active(Some(id));
        let Some(line) = line else {
            return;
        };
        let Some(pane) = self.panes.get_mut(self.focus) else {
            return;
        };
        let rows = pane.rows();
        let line = line.saturating_sub(1);
        pane.place((line, 0), false);
        if let Some(view) = pane.view_mut()
            && (line < view.top || line >= view.top + rows)
        {
            // Out of view, it comes to the middle, with what leads to it above.
            view.top = line.saturating_sub(rows / 2);
        }
    }

    /// What a program's part said, as messages: its actions go to the program as `Act`s
    /// (never predicted, so at no revision), its watches as they are, and its copies to the
    /// clipboard.
    pub fn program_out(&mut self, id: ObjectId, said: Vec<Said>) -> Vec<Out> {
        (said.into_iter())
            .map(|said| match said {
                Said::Act(action) => {
                    self.serial += 1;
                    self.send(id, 0, action)
                }
                Said::Watch(watch) => Out::Send(ClientMsg::Watch(watch)),
                Said::Clipboard(text) => {
                    self.said = Some("Copied".into());
                    Out::Clipboard(text)
                }
            })
            .collect()
    }

    /// Acts on the focused pane's document, while it shows.
    fn act(&mut self, replica: &Replica, action: Action) -> Vec<Out> {
        match self.file() {
            Some(id) => self.act_on(replica, id, action),
            None => Vec::new(),
        }
    }

    /// What the foot says of the browser: while an agent's action runs, or with its tab in
    /// front here.
    fn browsing<'a>(&self, replica: &'a Replica) -> Option<&'a cellix_wire::state::Browsing> {
        let front = (replica.shell.programs.iter())
            .any(|p| self.side.open && self.side.active == Some(p.id) && p.browser);
        (replica.browsing.as_ref()).filter(|line| line.running || front)
    }

    /// Closes a file's tab. One with unsaved edits is asked about first.
    fn close_file(&mut self, replica: &Replica, id: ObjectId) -> Vec<Out> {
        let out = self.act_on(replica, id, Action::Close);
        let unsaved = (replica.shell.tabs.iter()).any(|tab| tab.id == id && tab.dirty);
        self.closing = unsaved.then_some(self.serial);
        out
    }

    /// Acts on an object, at the revision the replica holds of it.
    pub fn act_on(&mut self, replica: &Replica, id: ObjectId, action: Action) -> Vec<Out> {
        self.serial += 1;
        if let Action::Command(name) = &action
            && let Some(command) = crate::commands::by_id(name)
            && crate::commands::on_workspace(command)
            // While another page stands over the file, its fields still take
            // input until the terminal appears.
            && self.over().is_none()
            && (command != cellix_input::Command::ToggleTerminal
                || replica.shell.programs.is_empty())
        {
            self.launching = Some(launch::Launch::new(self.serial));
        }
        let revision = replica.doc(id).map_or(0, |d| d.head.revision);
        let action = match action {
            Action::Command(command) => self.at_selection(replica, id, command),
            action => action,
        };
        vec![self.send(id, revision, action)]
    }

    /// A command on a file, with what this window has selected there: the host's own caret is
    /// wherever another window left it.
    fn at_selection(&self, replica: &Replica, id: ObjectId, command: String) -> Action {
        let here = replica.minor >= cellix_wire::state::COMMAND_AT_SINCE && self.file() == Some(id);
        let doc = here.then(|| self.shown(replica, id)).flatten();
        let place = doc.filter(|doc| doc.known).and_then(|doc| {
            let pane = &self.panes[self.focus];
            let (from, to) = pane.range(&doc)?;
            let view = pane.view();
            let first = view.anchor.is_some_and(|anchor| view.caret < anchor);
            Some(if first { (to, from) } else { (from, to) })
        });
        match place {
            Some((anchor, head)) => Action::CommandAt {
                command,
                anchor,
                head,
            },
            None => Action::Command(command),
        }
    }

    fn send(&self, target: ObjectId, revision: u64, action: Action) -> Out {
        Out::Send(ClientMsg::Act(Act {
            epoch: self.epoch,
            serial: self.serial,
            target,
            revision,
            action,
        }))
    }
}

/// Ranges sorted, with those that meet or overlap made one.
fn merged(mut ranges: Vec<Lines>) -> Vec<Lines> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Lines> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests;

/// How round a sheet's corners are, as a percentage of a row: the frame route's.
const SHEET_RADIUS: u8 = 28;

/// The edges of the file's sheet, from the tree to the side pane's column and down to the
/// status row, and of the side pane's, half way into its column: their corners cut round in
/// the frame's colour and the theme's line round each, as the frame route draws its sheets.
/// A sheet under two cells either way has none.
fn sheet_edges(theme: &Theme, layout: &Layout, w: u16, grid: &mut Grid) {
    let rows = f32::from(layout.status.y);
    let left = f32::from(layout.tabs.x);
    let under = layout.side.is_some_and(|side| side.under);
    // Under the file, the pane is the lower part of the file's sheet. A drawer over the file
    // stands where that was.
    if layout
        .side
        .is_some_and(|side| side.under && side.tabs.x != layout.tabs.x)
    {
        return;
    }
    let beside = layout.side.filter(|_| !under);
    let right = (beside.filter(|side| !side.left)).map_or(w, |side| side.divider.x);
    let main = Bounds::cells(left, 0.0, f32::from(right) - left, rows);
    let side = beside.map(|side| {
        let x = f32::from(side.divider.x) + if side.divider.w > 0 { 0.5 } else { 0.0 };
        let end = if side.left { side.tabs.right() } else { w };
        Bounds::cells(x, 0.0, f32::from(end) - x, rows)
    });
    let least = cellix_render::UNIT * 2;
    for bounds in [Some(main), side].into_iter().flatten() {
        if bounds.w < least || bounds.h < least {
            continue;
        }
        grid.corners(
            bounds,
            SHEET_RADIUS,
            theme.activity.bg,
            cellix_render::ALL_CORNERS,
        );
        grid.panel(bounds, SHEET_RADIUS, None, Some(theme.border));
    }
}
