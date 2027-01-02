//! The command palette in a state window (#115 step 4): Ctrl+Shift+P or F1 opens it over the
//! window, drawn with the palette a frame window draws (`crate::palette`), and its field, its
//! keys and its presses work as a frame window's do. A command picked goes to the server as
//! `Action::Command` by its id (`commands::IDS`), aimed at the file in front; what the window
//! does itself, as Select All and the next tab, it does at once.
//!
//! It lists the commands whose work a state window shows: what edits or saves the file in
//! front, what the window does itself, and what works on the workspace (`commands::on_workspace`:
//! the agents and the terminal, which go to the shell, and whose programs the side pane shows).
//! The rest open surfaces of the server's own view, which a state window doesn't draw yet, or
//! act on the server's process, as Quit would.

mod branches;
mod folders;
mod git;
mod names;
mod quick;
mod turns;

use std::collections::HashMap;

use cellix_input::{Command, Format as F, Key as InputKey, KeyEvent};
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::settings::SETTINGS_MINOR;
use cellix_wire::state::{
    Action, PROJECT_TASKS_SINCE, RECENT_SINCE, REVIEW_SINCE, RecentList, RecentPress, SHELL,
    TaskList, TaskPress, TaskRow,
};
use cellix_wire::{Input, MouseKind};

use crate::commands::{
    COMMANDS, Runs, id_of, on_machine, on_review, on_window, on_workspace, runs, says,
};
use crate::field::TextBox;
use crate::palette::{self, Row, Shown, command_parts, command_rank};
use crate::settings_page::{Control, FONT_SIZES};
use crate::theme::Theme;

use super::super::replica::Replica;
use super::{Out, Window};

/// How many commands picked lately lead the list, as a frame window's do.
const RECENT: usize = 6;
/// The headings over the commands picked lately and the rest.
pub const RECENTLY_USED: &str = "RECENTLY USED";
pub const OTHER_COMMANDS: &str = "OTHER COMMANDS";

/// The window's own arrangement, which needs no server (`panes.rs`).
pub(super) fn on_panes(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        SplitPane
            | FocusNextPane
            | MaximizePane
            | MaximizeEditor
            | SplitSideRight
            | SplitSideDown
            | ZoomSplit
            | Layout(_)
            | NextLayout
            | PreviousLayout
            | LayoutMenu
            | SaveLayout
            | ManageLayouts
    )
}

/// A notebook's, which the window sends as presses on the cells it shows (`notebook_command`).
fn on_notebook(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        RunCell | RunAllCells | ClearOutputs | InterruptKernel | RestartKernel
    )
}

/// The side pane's own, which stands beside a page as beside a file.
fn on_side(command: Command) -> bool {
    on_panes(command)
        && !matches!(
            command,
            Command::SplitPane | Command::FocusNextPane | Command::MaximizeEditor
        )
}

/// How a file is laid out in the window, which an older server doesn't say (1.107).
fn on_layout(command: Command) -> bool {
    matches!(command, Command::ToggleWordWrap | Command::MarkdownPreview)
}

/// What the client does around its workspaces: the layer above them, and moving between them.
fn layered(command: Command) -> bool {
    matches!(
        command,
        Command::ShowInbox
            | Command::ShowWorkspaces
            | Command::NextWorkspace
            | Command::PreviousWorkspace
    )
}

/// The commands a state window lists.
fn offered(command: Command, settings: bool, review: bool, setup: bool) -> bool {
    use Command::*;
    if crate::commands::on_setup(command) {
        return setup;
    }
    on_workspace(command)
        || on_machine(command)
        || (settings && on_window(command))
        || on_panes(command)
        || says(command)
        || on_notebook(command)
        || (review && on_review(command))
        || matches!(
            command,
            Save | CloseTab
                | FindInFile
                | ReplaceInFile
                | Undo
                | Redo
                | SelectAll
                | NextTab
                | PreviousTab
                | TogglePanel
                | ShowAgents
                | CloseDock
                | OpenInBrowser
                | DocumentNotes
                | CommentPage
                | AskPage
                | NextComment
                | PreviousComment
                | AnchorNext
                | AnchorPrevious
                | ZoomIn
                | ZoomOut
                | ResetZoom
                | AcceptProposal
                | RejectProposal
                | ToggleComment
                | DuplicateLine
                | ToggleWordWrap
                | MarkdownPreview
                | MoveLineUp
                | FormatDocument
                | AcceptChange
                | RejectChange
                | AcceptAllChanges
                | RejectAllChanges
                | AcceptCurrent
                | AcceptIncoming
                | AcceptBoth
                | Format(
                    F::Bold | F::Italic | F::Code | F::Heading | F::Bullet | F::Task | F::Quote
                )
        )
}

/// A row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Gap,
    Header(&'static str),
    Command(&'static str, Command),
    /// One of the person's own layouts, by its place in `Open::layouts`.
    Layout(usize),
    Picture(usize),
    File(usize),
    Agent(usize),
    TaskHeader(usize),
    Task(usize),
    Recent(usize),
    Todo(usize),
    Folder(usize),
    FolderNote(usize),
    Branch(usize),
    NewBranch,
    /// A row of Git's, by its place in the list.
    Git(usize),
    Font(usize),
}

impl Entry {
    fn divider(self) -> bool {
        matches!(
            self,
            Self::Gap | Self::Header(_) | Self::TaskHeader(_) | Self::FolderNote(_)
        )
    }
}

/// The palette while it's open: what's typed, the list, what matches it, the picked row and
/// the first in view.
#[derive(Debug, Default)]
struct Open {
    fonts: Option<Fonts>,
    folders: Option<Box<folders::Folders>>,
    branches: Option<cellix_wire::branches::List>,
    git: Option<cellix_wire::git::List>,
    /// The list is of a chat's turns.
    turns: bool,
    /// The list is of what the page of this document can cite.
    cites: Option<cellix_wire::state::ObjectId>,
    files: Option<Box<quick::Files>>,
    tasks: Option<TaskList>,
    recent: Option<RecentList>,
    todo_choices: Option<Vec<super::todos::Choice>>,
    /// The person's own layouts, each with its number.
    layouts: Vec<(String, usize)>,
    quick_commands: bool,
    agents: Option<Vec<(cellix_wire::state::ObjectId, String)>>,
    pictures: Option<cellix_wire::comments::PictureFiles>,
    waiting: Option<u64>,
    query: TextBox,
    items: Vec<Entry>,
    matches: Vec<usize>,
    selected: usize,
    top: usize,
    /// Each command's keys, shown at its far end.
    keys: HashMap<Command, String>,
}

/// Settings' list of fonts, or of their sizes, dropped from the control that opens it.
#[derive(Debug)]
struct Fonts {
    rows: Vec<String>,
    of: crate::settings_page::Control,
    at: Rect,
    above: bool,
}

/// What a press on the palette did.
enum Pressed {
    Pick,
    Stay,
    Outside,
}

/// The window's command palette, and the commands picked from it lately, the last first.
#[derive(Debug, Default)]
pub struct Palette {
    pub(super) quick: bool,
    disabled_starters: cellix_wire::state::DisabledStarters,
    tasks: bool,
    /// New Document, the guide and VS Code's settings (1.107).
    start: bool,
    /// A terminal's window: Desktop opens folders itself.
    framed: bool,
    recent: bool,
    branches: bool,
    git: bool,
    names: bool,
    /// The bar's own pages open over the workspaces: Desktop has them in its window.
    layer: bool,
    /// Review shows an agent's work in its worktree.
    branch_work: bool,
    /// Code folds in the file in front, and some of it is folded here.
    folds: bool,
    folded: bool,
    task: bool,
    /// The file in front is a LaTeX one, or one written as Markdown.
    latex: bool,
    markdown: bool,
    walking: bool,
    preview: Option<quick::Origin>,
    pub(super) loading: Option<(cellix_wire::state::ObjectId, super::Place)>,
    before_jump: Vec<quick::Origin>,
    after_jump: Vec<quick::Origin>,
    /// Ctrl+V can use the first line of the last file selection copied here.
    pub(super) copied_line: String,
    open: Option<Open>,
    used: Vec<Command>,
    /// Whether the server sends the Settings page (1.37), so Open Settings is offered.
    pub settings: bool,
    pub setup: bool,
    wrap: bool,
    /// Whether this window can show the Agents layout (`Window::layouts`).
    agents_page: bool,
    /// The person's own layouts it lists, each with its number.
    pub(super) layouts: Vec<(String, usize)>,
    /// Whether the server sends Review's diff pages (1.49), so Review Changes is offered.
    pub review: bool,
    pub(super) plan: bool,
    pub(super) ports: bool,
    compass: bool,
    compass_side: bool,
    outline: bool,
    context: bool,
    machine: bool,
    source: bool,
    todos: bool,
    todo_picker: bool,
    pub(super) comments: bool,
    pub(super) add_comment: bool,
    ask: bool,
    pub(super) remote: bool,
    pub(super) delivery: bool,
    pub(super) review_with: bool,
    pub(super) worktree: bool,
    pub(super) tracking: bool,
    explorer: bool,
    pub(super) carets: bool,
    pub(super) project: bool,
    pub(super) definition: bool,
    pub(super) language: bool,
    /// The keys the person set for the window's view (1.38), shown beside their commands.
    pub keybindings: HashMap<String, Vec<String>>,
}

impl Palette {
    pub(super) fn choosing_todo(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.todo_choices.is_some())
    }

    pub fn field(&self) -> Option<&TextBox> {
        self.open.as_ref().map(|o| &o.query)
    }

    pub fn bounds(&self, screen: Rect) -> Option<Rect> {
        self.open.as_ref().map(|o| o.shown().shown(screen))
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn paste(&mut self, line: &str) {
        if let Some(open) = &mut self.open {
            open.query.insert(line);
            open.filter();
            if let Some(files) = &mut open.files {
                files.pasted = true;
            }
        }
    }

    /// Opens it, its field empty: the commands picked lately first, under their heading, and
    /// every other by name, as VS Code lists them.
    pub fn open(&mut self) {
        let listed = |command: &Command| COMMANDS.iter().find(|(_, c)| c == command).copied();
        let lists = |command| {
            if crate::agents::disabled(command, self.disabled_starters) {
                return false;
            }
            if on_layout(command) && !self.wrap {
                return false;
            }
            // The browser opens from here on the servers that bring back what stopped.
            if command == Command::ShowBrowser {
                return self.wrap;
            }
            if command == Command::Layout(2) && !self.agents_page {
                return false;
            }
            if says(command) && command != Command::DocumentNotes {
                return self.wrap;
            }
            // An older server keeps no layouts.
            if command == Command::SaveLayout && !self.wrap {
                return false;
            }
            offered(command, self.settings, self.review, self.setup)
                || (self.quick
                    && matches!(
                        command,
                        Command::QuickOpen
                            | Command::GoToSymbol
                            | Command::GoToWorkspaceSymbol
                            | Command::GoToLine
                            | Command::GoBack
                            | Command::GoForward
                            | Command::ListAgents
                            | Command::ToggleSidebar
                    ))
                || (self.start && super::start_page::command(command))
                || (self.start && self.framed && command == Command::OpenWorkspace)
                || (self.branches && command == Command::SwitchBranch)
                || (self.git && git::command(command))
                || (self.names
                    && matches!(
                        command,
                        Command::SaveReview
                            | Command::RenamePaneTab
                            | Command::ShowAllTurns
                            | Command::FindAllTurns
                    ))
                || (self.task && matches!(command, Command::ShowAgentTask | Command::UndoTurn))
                || (self.latex && matches!(command, Command::BuildPdf | Command::ExportPdf))
                || (self.latex && self.names && command == Command::ShowInPdf)
                || (self.markdown && matches!(command, Command::ExportPdf | Command::ExportWord))
                || (self.recent && command == Command::OpenRecent)
                || (self.tasks
                    && matches!(
                        command,
                        Command::RunTask | Command::RunBuildTask | Command::RerunLastTask
                    ))
                || (self.compass && command == Command::ShowCompass)
                || (self.compass_side && super::compass::command(command))
                || (self.outline && command == Command::ShowOutline)
                || (self.context && command == Command::ShowAgentContext)
                || (self.machine && command == Command::ShowMachine)
                || (self.layer && layered(command))
                || (self.branch_work
                    && matches!(command, Command::MergeAgentWork | Command::DiscardAgentWork))
                || (self.folds && matches!(command, Command::Fold | Command::FoldAll))
                || (self.folded && matches!(command, Command::Unfold | Command::UnfoldAll))
                || (self.source
                    && matches!(
                        command,
                        Command::ShowSourceControl | Command::ShowHistory | Command::Commit
                    ))
                || (self.todos && command == Command::ShowTodos)
                || (self.todo_picker && command == Command::OpenTodoList)
                || (self.ports && command == Command::ShowPorts)
                || (self.comments && command == Command::ShowComments)
                || (self.remote && command == Command::ReviewRemoteDoc)
                || (self.add_comment && command == Command::AddComment)
                || (self.ask && command == Command::AskAgent)
                || (self.worktree && command == Command::NewWorktree)
                || (self.review_with && command == Command::ReviewWith)
                || (self.delivery && matches!(command, Command::CheckReview | Command::SendToAgent))
                || (self.tracking && super::carets::track_command(command, false).is_some())
                || (self.explorer && super::tree_menu::on_explorer(command))
                || (self.carets && super::carets::command(command).is_some())
                || (self.project
                    && matches!(command, Command::FindInProject | Command::ReplaceInProject))
                || (self.definition && command == Command::GoToDefinition)
                || (self.language && super::language::command(command))
                || (self.plan && matches!(command, Command::ApprovePlan | Command::SendBackPlan))
        };
        let used: Vec<Entry> = (self.used.iter())
            .filter(|command| lists(**command))
            .filter_map(listed)
            .map(|(label, command)| Entry::Command(label, command))
            .collect();
        let mut rest: Vec<&(&'static str, Command)> = (COMMANDS.iter())
            .filter(|(_, command)| lists(*command) && !self.used.contains(command))
            .collect();
        rest.sort_by_cached_key(|(label, _)| label.to_lowercase());
        let mut items = Vec::new();
        if !used.is_empty() {
            items.push(Entry::Header(RECENTLY_USED));
            items.extend(used);
            items.push(Entry::Header(OTHER_COMMANDS));
        }
        items.extend(rest.into_iter().map(|(l, c)| Entry::Command(l, *c)));
        items.extend((0..self.layouts.len()).map(Entry::Layout));
        let keys = crate::keys::shortcuts(&self.keybindings).into_iter();
        let keys = keys.filter_map(|s| Some((s.command, s.keys.first()?.clone())));
        let mut open = Open {
            fonts: None,
            folders: None,
            branches: None,
            git: None,
            turns: false,
            cites: None,
            files: None,
            quick_commands: false,
            agents: None,
            tasks: None,
            recent: None,
            todo_choices: None,
            layouts: self.layouts.clone(),
            pictures: None,
            waiting: None,
            query: TextBox::default(),
            items,
            matches: Vec::new(),
            selected: 0,
            top: 0,
            keys: keys.collect(),
        };
        open.filter();
        self.open = Some(open);
    }

    pub(super) fn choosing_picture(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| o.waiting.is_some() || o.pictures.is_some())
    }

    pub(super) fn browse_pictures(&mut self, serial: u64) {
        self.open = Some(Open {
            fonts: None,
            folders: None,
            branches: None,
            git: None,
            turns: false,
            cites: None,
            files: None,
            quick_commands: false,
            agents: None,
            tasks: None,
            recent: None,
            todo_choices: None,
            layouts: Vec::new(),
            pictures: None,
            waiting: Some(serial),
            query: TextBox::default(),
            items: Vec::new(),
            matches: Vec::new(),
            selected: 0,
            top: 0,
            keys: HashMap::new(),
        });
    }

    pub(super) fn pictures(&mut self, result: &cellix_wire::comments::PictureFiles) {
        let Some(open) = self
            .open
            .as_mut()
            .filter(|o| o.waiting == Some(result.serial))
        else {
            return;
        };
        open.waiting = None;
        open.items = (0..result.files.len()).map(Entry::Picture).collect();
        open.pictures = Some(result.clone());
        open.filter();
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// The command picked, counted among those picked lately.
    fn picked(&mut self) -> Option<Command> {
        let open = self.open.take()?;
        let command = match open.current()? {
            Entry::Command(_, command) => command,
            Entry::Layout(at) => return Some(Command::Layout(open.layouts[at].1)),
            _ => return None,
        };
        self.used.retain(|used| *used != command);
        self.used.insert(0, command);
        self.used.truncate(RECENT);
        Some(command)
    }

    /// Draws it, if it's open, centred on `screen`, the row under `hover` lit.
    pub fn draw(
        &self,
        grid: &mut Grid,
        screen: Rect,
        hover: Option<(u16, f32)>,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let Some(open) = &self.open else {
            return;
        };
        let typed = open.typed();
        let row = |at: usize, _picked: bool| {
            let index = open.matches[at];
            let shown = match open.items[index] {
                Entry::Gap => Row::Gap,
                Entry::Header(name) => Row::Header(name.into()),
                Entry::Folder(index) | Entry::FolderNote(index) => {
                    open.folders.as_ref().unwrap().row(index, typed, theme)
                }
                Entry::Branch(index) => {
                    let (name, when) = &open.branches.as_ref().unwrap().rows[index];
                    Row::Pick(command_parts(name, typed, Some(when)))
                }
                Entry::NewBranch => Row::Pick(command_parts(palette::NEW_BRANCH, typed, None)),
                Entry::Git(index) => {
                    let row = &open.git.as_ref().unwrap().rows[index];
                    Row::Pick(command_parts(&row.label, typed, Some(&row.note)))
                }
                Entry::File(index) => open.files.as_ref().unwrap().row(index, _picked, theme),
                Entry::Todo(index) => {
                    let row = &open.todo_choices.as_ref().unwrap()[index];
                    Row::Pick(command_parts(&row.label, typed, Some(&row.owner)))
                }
                Entry::Recent(index) => {
                    let row = &open.recent.as_ref().unwrap().rows[index];
                    Row::Pick(quick::path_parts(&row.label, typed, row.folder))
                }
                Entry::TaskHeader(index) | Entry::Task(index) => {
                    match &open.tasks.as_ref().unwrap().rows[index] {
                        TaskRow::Header(name) => Row::Header(name.clone()),
                        TaskRow::Command {
                            label,
                            aside,
                            default_build,
                        } => Row::Pick(palette::Parts {
                            words: label.clone(),
                            aside: aside.clone(),
                            hits: palette::picked_out(typed, label, false),
                            far: default_build.then(|| "default build · Ctrl+Shift+B".into()),
                            ..Default::default()
                        }),
                    }
                }
                Entry::Font(index) => {
                    let name = &open.fonts.as_ref().unwrap().rows[index];
                    Row::Pick(command_parts(name, typed, None))
                }
                Entry::Agent(index) => Row::Pick(command_parts(
                    &open.agents.as_ref().unwrap()[index].1,
                    typed,
                    None,
                )),
                Entry::Picture(index) => {
                    let name = &open.pictures.as_ref().unwrap().files[index];
                    let mut parts = command_parts(name, typed, None);
                    parts.path = true;
                    Row::Pick(parts)
                }
                Entry::Layout(at) => Row::Pick(command_parts(&open.layouts[at].0, typed, None)),
                Entry::Command(label, command) => {
                    let keys = open.keys.get(&command).map(String::as_str);
                    Row::Pick(command_parts(label, typed, keys))
                }
            };
            (index, shown)
        };
        open.shown()
            .draw(grid, screen, hover, &row, (measure, theme));
    }
}

impl Open {
    fn typed(&self) -> &str {
        let text = self.query.text();
        if self.quick_commands {
            text.strip_prefix('>').unwrap_or(text)
        } else {
            text
        }
    }
    fn shown(&self) -> Shown<'_> {
        let files = self.files.as_deref();
        Shown {
            query: &self.query,
            hint: if let Some(fonts) = &self.fonts {
                fonts.hint()
            } else if files.is_some() {
                palette::QUICK_HINT
            } else if self.folders.is_some() {
                palette::FOLDERS_HINT
            } else if self.branches.is_some() {
                palette::BRANCHES_HINT
            } else if let Some(list) = &self.git {
                &list.hint
            } else if self.todo_choices.is_some() {
                "Open a to-do"
            } else if self.recent.is_some() {
                "Open a recent folder or file"
            } else if let Some(list) = &self.tasks {
                if list.builds {
                    "Select the build task to run"
                } else {
                    "Select the project command to run"
                }
            } else if self.agents.is_some() {
                "Find a running agent"
            } else if self.waiting.is_some() || self.pictures.is_some() {
                "Find a project picture"
            } else {
                "Type to search"
            },
            status: files
                .and_then(|f| f.list.as_ref()?.status.as_deref())
                .or_else(|| {
                    self.pictures
                        .as_ref()
                        .filter(|p| p.limited)
                        .map(|_| "First pictures only")
                })
                .or_else(|| {
                    let row = self.picked_folder().filter(|_| !self.query.is_empty())?;
                    palette::folder_status(row)
                }),
            icons: files.is_some() || self.recent.is_some() || self.folders.is_some(),
            floating: self.folders.is_some(),
            nothing: match self.query.is_empty() {
                _ if files.is_some_and(|f| f.list.as_ref().is_none_or(|l| l.walking)) => {
                    "Looking for files…"
                }
                _ if self.folders.as_ref().is_some_and(|f| f.list.is_none()) => {
                    "Looking for folders…"
                }
                _ if self.branches.is_some() && self.items.is_empty() => "Looking for branches…",
                _ if self.cites.is_some() && self.items.is_empty() => "Reading the bibliography…",
                _ if self.git.is_some() && self.items.is_empty() => "Asking Git…",
                _ if self.tasks.as_ref().is_some_and(|t| t.rows.is_empty()) => {
                    "Looking for project commands…"
                }
                _ if self.recent.as_ref().is_some_and(|r| r.rows.is_empty()) => {
                    "Looking for recent folders and files…"
                }
                _ if self.todo_choices.as_ref().is_some_and(Vec::is_empty) => "Looking for to-dos…",
                _ if self.waiting.is_some() => "Looking for pictures…",
                _ if files.is_some() && self.query.trim_start().starts_with(':') => {
                    "Type the number of a line to go to"
                }
                true if self.agents.is_some() => "No agents running",
                true if self.pictures.is_some() => "No pictures in this project",
                true => "Nothing to list",
                false => "No matches",
            },
            count: self.matches.len(),
            top: self.top,
            selected: self.selected,
            most: match &self.fonts {
                Some(_) => palette::DROPPED_ROWS,
                None => palette::ROWS,
            },
            above: self.fonts.as_ref().is_some_and(|f| f.above),
        }
    }

    fn current(&self) -> Option<Entry> {
        self.items.get(*self.matches.get(self.selected)?).copied()
    }

    fn divider(&self, row: usize) -> bool {
        self.items[self.matches[row]].divider()
    }

    /// Lists what fits what's typed, best first, from the top: with nothing typed, the list
    /// in its own order, the first command picked.
    fn filter(&mut self) {
        // The rows stay until those for what's typed now are here.
        if let Some(folders) = &mut self.folders {
            folders.changed();
            return;
        }
        if let Some(files) = &mut self.files {
            files.changed();
            self.items.clear();
            self.matches.clear();
            self.top = 0;
            self.selected = 0;
            return;
        }
        let typed = self.typed().to_string();
        if typed.is_empty() {
            self.matches = (0..self.items.len()).collect();
            self.selected = (0..self.matches.len())
                .find(|&row| !self.divider(row))
                .unwrap_or(0);
        } else {
            let mut scored: Vec<(i32, usize)> = (self.items.iter().enumerate())
                .filter_map(|(i, item)| match item {
                    Entry::Command(label, command) => {
                        Some((command_rank(&typed, label, *command)?, i))
                    }
                    Entry::Layout(at) => {
                        Some((palette::fuzzy_score(&typed, &self.layouts[*at].0)?, i))
                    }
                    Entry::Gap
                    | Entry::Header(_)
                    | Entry::File(_)
                    | Entry::Folder(_)
                    | Entry::FolderNote(_)
                    | Entry::TaskHeader(_) => None,
                    Entry::Branch(index) => Some((
                        palette::fuzzy_score(&typed, &self.branches.as_ref()?.rows[*index].0)?,
                        i,
                    )),
                    Entry::Git(index) => Some((
                        palette::fuzzy_score(&typed, &self.git.as_ref()?.rows[*index].label)?,
                        i,
                    )),
                    Entry::NewBranch => {
                        Some((palette::fuzzy_score(&typed, palette::NEW_BRANCH)?, i))
                    }
                    Entry::Todo(index) => Some((
                        palette::fuzzy_score(&typed, &self.todo_choices.as_ref()?[*index].label)?,
                        i,
                    )),
                    Entry::Recent(index) => Some((
                        palette::fuzzy_score(&typed, &self.recent.as_ref()?.rows[*index].label)?,
                        i,
                    )),
                    Entry::Task(index) => {
                        let TaskRow::Command { label, .. } = &self.tasks.as_ref()?.rows[*index]
                        else {
                            return None;
                        };
                        Some((palette::fuzzy_score(&typed, label)?, i))
                    }
                    Entry::Font(index) => Some((
                        palette::fuzzy_score(&typed, &self.fonts.as_ref()?.rows[*index])?,
                        i,
                    )),
                    Entry::Agent(index) => Some((
                        palette::fuzzy_score(&typed, &self.agents.as_ref()?[*index].1)?,
                        i,
                    )),
                    Entry::Picture(index) => Some((
                        palette::fuzzy_score(&typed, &self.pictures.as_ref()?.files[*index])?,
                        i,
                    )),
                })
                .collect();
            scored.sort_by_key(|(score, i)| (-score, *i));
            self.matches = scored.into_iter().map(|(_, i)| i).collect();
            self.selected = 0;
        }
        self.top = 0;
        self.show_picked();
    }

    fn move_by(&mut self, delta: isize) {
        let len = self.matches.len();
        self.selected = palette::step(len, self.selected, delta, |row| self.divider(row));
        self.show_picked();
    }

    fn show_picked(&mut self) {
        let len = self.matches.len();
        self.top = palette::in_view(len, self.selected, self.top, |row| self.divider(row));
    }

    /// Up, Down and the page keys move the pick; the rest edit what's typed, as in any box.
    fn key(&mut self, key: KeyEvent) {
        match key.key {
            InputKey::Up => self.move_by(-1),
            InputKey::Down => self.move_by(1),
            InputKey::PageUp => self.move_by(-palette::PAGE),
            InputKey::PageDown => self.move_by(palette::PAGE),
            _ => {
                let was = self.query.text().to_string();
                self.query.key(key);
                if self.query != was {
                    self.filter();
                }
            }
        }
    }

    /// A press at `(x, y)`, with its fractions: on a row, picks it, but for a heading; on
    /// the field, puts the caret there; outside, closes the palette.
    fn press(&mut self, screen: Rect, (x, y): (f32, f32), measure: &dyn Measure) -> Pressed {
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        let shown = self.shown();
        if let Some(row) = shown.row_at(screen, (at.0, y), measure) {
            if self.divider(row) {
                return Pressed::Stay;
            }
            self.selected = row;
            return Pressed::Pick;
        }
        if !shown.shown(screen).contains(at.0, at.1) {
            return Pressed::Outside;
        }
        if at.1 == palette::area(screen).y {
            let place = shown.field_place(screen, x, measure);
            self.query.set_caret(place);
        }
        Pressed::Stay
    }

    fn wheel(&mut self, notches: isize) {
        self.top = palette::wheeled(self.matches.len(), self.top, notches);
    }
}

impl Fonts {
    fn hint(&self) -> &'static str {
        match self.of {
            Control::FontSize => crate::settings_page::FONT_SIZE_HINT,
            _ => crate::settings_page::FONT_HINT,
        }
    }
}

impl Window {
    /// Settings' fonts, or their sizes, dropped from `control` on a page that ends at `bottom`,
    /// the one in use picked.
    pub(super) fn open_fonts(
        &mut self,
        of: Control,
        font: &cellix_render::CodeFont,
        (control, bottom): (Rect, u16),
    ) {
        let (rows, picked) = if of == Control::FontSize {
            let rows = FONT_SIZES.map(|pt| format!("{pt} pt")).collect();
            (rows, font.points.saturating_sub(*FONT_SIZES.start()).into())
        } else {
            let rows = cellix_render::typeface::families().to_vec();
            let picked = rows.iter().position(|name| name == font.resolved());
            (rows, picked.unwrap_or_default())
        };
        let widest = rows.iter().map(|r| r.chars().count() as u16).max();
        let mut fonts = Fonts {
            rows,
            of,
            at: control,
            above: false,
        };
        let sized = (widest.unwrap_or(0), fonts.hint());
        (fonts.at, fonts.above) = palette::dropped(sized, fonts.rows.len(), control, bottom);
        let mut open = Open {
            items: (0..fonts.rows.len()).map(Entry::Font).collect(),
            fonts: Some(fonts),
            ..Open::default()
        };
        open.filter();
        open.move_by(picked as isize);
        self.palette.open = Some(open);
    }

    /// The control whose list of fonts is open, which is lit meanwhile.
    pub(super) fn choosing_font(&self) -> Option<Control> {
        let open = self.palette.open.as_ref()?;
        open.fonts.as_ref().map(|fonts| fonts.of.clone())
    }

    fn task_size(&self) -> (u16, u16) {
        let area = self.side.open_area(self.size, self.side_left(), false);
        let body = self.side.grouped(area).body;
        (body.w.max(1), body.h.max(1))
    }

    /// The query can be edited before the rows arrive. A late reply
    /// after Escape or a new request never opens a picker.
    /// Freeze the exact row versions offered to this picker. A log update
    /// must never move a different task under Enter.
    fn fill_todo_picker(&mut self) {
        let Some(open) = self
            .palette
            .open
            .as_mut()
            .filter(|o| o.todo_choices.as_ref().is_some_and(Vec::is_empty))
        else {
            return;
        };
        let Some(rows) = self.todos.choices() else {
            return;
        };
        if rows.is_empty() {
            self.palette.close();
            self.said = Some("There are no to-dos".into());
            return;
        }
        open.items = (0..rows.len()).map(Entry::Todo).collect();
        open.todo_choices = Some(rows);
        open.filter();
    }

    pub(super) fn take_picker_list(&mut self, replica: &Replica, applied: &super::Applied) {
        if self.palette.choosing_todo() {
            if applied.snapshot {
                self.palette.close();
            } else {
                self.fill_todo_picker();
            }
            return;
        }
        self.take_branches(replica, applied);
        self.take_git_list(replica, applied);
        self.take_review_name(applied);
        let Some(open) = self.palette.open.as_mut() else {
            return;
        };
        if let Some(list) = &open.recent {
            if applied.snapshot {
                self.palette.close();
                return;
            }
            if !list.rows.is_empty() || replica.through < list.serial {
                return;
            }
            let Some(answer) = applied.recent.as_ref().filter(|a| a.serial == list.serial) else {
                self.palette.close();
                return;
            };
            for (index, row) in answer.rows.iter().enumerate() {
                if index > 0 && !row.folder && answer.rows[index - 1].folder {
                    open.items.push(Entry::Gap);
                }
                open.items.push(Entry::Recent(index));
            }
            open.recent = Some(answer.clone());
            open.filter();
            return;
        }
        let Some(list) = &open.tasks else {
            return;
        };
        if applied.snapshot {
            self.palette.close();
            return;
        }
        if !list.rows.is_empty() || replica.through < list.serial {
            return;
        }
        let Some(answer) = applied.tasks.as_ref().filter(|a| a.serial == list.serial) else {
            self.palette.close();
            return;
        };
        open.items = answer
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| match row {
                TaskRow::Header(_) => Entry::TaskHeader(index),
                TaskRow::Command { .. } => Entry::Task(index),
            })
            .collect();
        open.tasks = Some(answer.clone());
        open.filter();
    }

    pub(super) fn open_commands(&mut self, replica: &Replica) {
        self.palette.recent = replica.minor >= RECENT_SINCE;
        self.palette.layer = self.foot.framed && replica.minor >= cellix_wire::LAYER_SINCE;
        self.palette.branch_work = self.branch_work().is_some();
        (self.palette.folds, self.palette.folded) = self.can_fold(replica);
        let facts = self.file().and_then(|id| {
            let tab = replica.shell.tabs.iter().find(|tab| tab.id == id)?;
            tab.facts.as_ref()
        });
        // An older server builds for the windows it draws alone.
        let builds = replica.minor >= cellix_wire::task::SINCE;
        let is = |language| builds && facts.is_some_and(|facts| facts.language == language);
        (self.palette.latex, self.palette.markdown) = (is("LaTeX"), is("Markdown"));
        self.palette.task = replica.minor >= cellix_wire::task::SINCE;
        self.palette.branches = replica.minor >= cellix_wire::branches::SINCE;
        self.palette.git = replica.minor >= cellix_wire::git::SINCE;
        self.palette.names = replica.minor >= cellix_wire::names::SINCE;
        self.palette.framed = self.foot.framed;
        self.palette.start = replica.minor >= cellix_wire::start_page::SINCE;
        self.palette.tasks = replica.minor >= PROJECT_TASKS_SINCE;
        self.palette.disabled_starters = replica.shell.disabled_starters;
        self.palette.quick = replica.minor >= cellix_wire::state::QUICK_SINCE;
        self.palette.settings = replica.minor >= SETTINGS_MINOR;
        self.palette.setup = replica.minor >= cellix_wire::state::SETUP_SINCE;
        self.palette.wrap = replica.minor >= cellix_wire::state::WRAP_SINCE;
        self.palette.agents_page = self.layouts(replica).any(|l| l.agents);
        self.palette.layouts = (self.layouts(replica))
            .filter(|l| l.index >= crate::splits::BUILTINS.len())
            .map(|l| (format!("Layout: {}", l.name), l.index))
            .collect();
        self.palette.review = replica.minor >= cellix_wire::state::REVIEW_SINCE;
        self.palette.plan = self.plan.palette();
        self.palette.explorer = replica.minor >= cellix_wire::explorer::SINCE;
        self.palette.tracking = replica.minor >= cellix_wire::state::TRACKING_SINCE;
        self.palette.carets = replica.minor >= cellix_wire::state::CARETS_SINCE;
        self.palette.project = replica.minor >= cellix_wire::state::PROJECT_SEARCH_SINCE;
        self.palette.definition = replica.minor >= cellix_wire::state::DEFINITION_SINCE;
        self.palette.language = replica.minor >= cellix_wire::state::LANGUAGE_SINCE;
        self.palette.comments = replica.minor >= cellix_wire::comments::SINCE;
        self.palette.remote = replica.minor >= cellix_wire::remote::SINCE;
        self.palette.add_comment = replica.minor >= cellix_wire::comments::ADD_SINCE;
        self.palette.ask = replica.minor >= cellix_wire::ask::SINCE;
        self.palette.worktree = replica.minor >= cellix_wire::state::WORKTREE_SINCE;
        self.palette.review_with = replica.minor >= cellix_wire::state::REVIEW_WITH_SINCE;
        self.palette.delivery = replica.minor >= cellix_wire::comments::SEND_SINCE;
        self.palette.todo_picker = replica.minor >= cellix_wire::state::TODO_LINKS_SINCE;
        self.palette.compass = replica.compass.is_some();
        self.palette.compass_side = self.terminal_compass(replica);
        self.palette.outline = replica.minor >= cellix_wire::state::OUTLINE_SINCE;
        self.palette.context = replica.minor >= cellix_wire::context::SINCE;
        self.palette.machine =
            self.foot.framed && replica.minor >= cellix_wire::state::MACHINE_SINCE;
        self.palette.source = replica.minor >= cellix_wire::source::SINCE;
        self.palette.todos = replica.minor >= cellix_wire::state::TODOS_SINCE;
        self.palette.ports = replica.minor >= cellix_wire::state::PORTS_SINCE;
        self.palette.open();
    }
    /// The screen the palette is centred on: the window's, moved off the panes' outer lines
    /// where it would stand on one, as a frame window moves it off its sheets'.
    pub(super) fn palette_screen(&self, measure: &dyn Measure) -> Rect {
        if let Some(fonts) = self.palette.open.as_ref().and_then(|o| o.fonts.as_ref()) {
            return fonts.at;
        }
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        if measure.in_cells() {
            return screen;
        }
        let layout = self.layout();
        let lines: Vec<f32> = match (layout.panes.first(), layout.panes.last()) {
            (Some(first), Some(last)) => vec![f32::from(first.x), f32::from(last.right())],
            _ => Vec::new(),
        };
        let clear = palette::screen_clear_of(screen, &lines, measure);
        if self.palette.open.as_ref().is_some_and(|open| {
            open.recent.is_some()
                || open.todo_choices.is_some()
                || open.tasks.is_some()
                || open.pictures.is_some()
                || open.waiting.is_some()
        }) && screen.w > 6
        {
            // When the chooser fills a narrow pane, moving it clear of
            // the sheet divider must not push its far edge offscreen.
            let area = palette::area(clear);
            if area.x < 2 || area.right() > screen.right() - 2 {
                return Rect::new(2, screen.y, screen.w - 4, screen.h);
            }
        }
        clear
    }

    /// Input while the palette is open: it has every key and press, as a frame window's
    /// does. Enter, or a press on a row, runs the command picked; Esc, or a press outside,
    /// closes it.
    pub(super) fn palette_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let screen = self.palette_screen(measure);
        let keys: Vec<KeyEvent> = match input {
            Input::Key { key, mods, .. } => vec![cellix_wire::key_event(*key, *mods)],
            // Typed text is its characters, a line break Enter, as a frame window takes it.
            Input::Text(text) => (text.chars())
                .filter_map(|c| {
                    Some(KeyEvent::plain(match c {
                        '\n' | '\r' => InputKey::Enter,
                        '\t' => InputKey::Tab,
                        c if c.is_control() => return None,
                        c => InputKey::Char(c),
                    }))
                })
                .collect(),
            Input::Mouse { kind, x, y, .. } => {
                return self.palette_mouse(replica, *kind, (*x, *y), screen, measure);
            }
        };
        let mut out = Vec::new();
        for key in keys {
            if self.bindings.command(key) == Some(Command::Paste)
                && self
                    .palette
                    .open
                    .as_ref()
                    .is_some_and(|open| open.files.is_some())
            {
                let text = self.palette.copied_line.clone();
                if !text.is_empty() {
                    self.palette.paste(&text);
                }
                continue;
            }
            let Some(open) = &mut self.palette.open else {
                break;
            };
            match key.key {
                InputKey::Esc => self.palette.close(),
                InputKey::Enter => out.extend(self.run_picked(replica, measure)),
                key if folders::goes_in(key) && open.folders.is_some() => open.enter_folder(),
                _ => {
                    open.key(key);
                    self.quick_mode(replica);
                }
            }
        }
        out
    }

    fn palette_mouse(
        &mut self,
        replica: &mut Replica,
        kind: MouseKind,
        (x, y): (f32, f32),
        screen: Rect,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(open) = &mut self.palette.open else {
            return Vec::new();
        };
        match kind {
            MouseKind::Move => {
                self.hover = Some((x.max(0.0) as u16, y.max(0.0) as u16));
                self.pointer = (x, y);
            }
            // The list is the only thing that scrolls while it's open, wherever the pointer is.
            MouseKind::ScrollUp => open.wheel(-1),
            MouseKind::ScrollDown => open.wheel(1),
            MouseKind::Left => match open.press(screen, (x, y), measure) {
                // The rows of an earlier search go as this one's come.
                Pressed::Pick if open.folders.as_ref().is_some_and(|f| !f.current()) => {}
                Pressed::Pick => return self.run_picked(replica, measure),
                Pressed::Stay => {}
                Pressed::Outside => self.palette.close(),
            },
            _ => {}
        }
        Vec::new()
    }

    /// Closes the palette and runs the command picked: what the window does itself at once,
    /// the rest as an action on the file in front.
    fn run_picked(&mut self, replica: &mut Replica, measure: &dyn Measure) -> Vec<Out> {
        if let Some(files) = self.palette.open.as_mut().and_then(|o| o.files.as_mut()) {
            files.enter = true;
            return Vec::new();
        }
        if let Some(folders) = self.palette.open.as_mut().and_then(|o| o.folders.as_mut()) {
            folders.enter = true;
            return Vec::new();
        }
        let picked = (self.pick_branch(replica))
            .or_else(|| self.pick_turn(replica))
            .or_else(|| self.pick_citation(replica))
            .or_else(|| self.pick_git(replica));
        if let Some(out) = picked {
            return out;
        }
        if let Some(open) = self.palette.open.as_ref() {
            if open.waiting.is_some() {
                return Vec::new();
            }
            if let Some(choices) = &open.todo_choices {
                let Some(Entry::Todo(index)) = open.current() else {
                    return Vec::new();
                };
                let target = choices[index].target.clone();
                self.palette.close();
                return self.begin_todo(replica, target);
            }
            if let Some(fonts) = &open.fonts {
                let Some(Entry::Font(index)) = open.current() else {
                    return Vec::new();
                };
                let press = match fonts.of {
                    Control::FontSize => {
                        let size = FONT_SIZES.start() + index as u16;
                        cellix_wire::settings::Press::UseFontSize(size)
                    }
                    _ => cellix_wire::settings::Press::UseFont(fonts.rows[index].clone()),
                };
                self.palette.close();
                let to = cellix_wire::state::SETTINGS;
                return self.act_on(replica, to, Action::Settings(press));
            }
            if let Some(list) = &open.recent {
                let Some(Entry::Recent(index)) = open.current() else {
                    return Vec::new();
                };
                let press = RecentPress::Pick {
                    serial: list.serial,
                    index: index as u32,
                };
                self.palette.close();
                return self.act_on(replica, SHELL, Action::OpenRecent(press));
            }
            if let Some(list) = &open.tasks {
                let Some(Entry::Task(index)) = open.current() else {
                    return Vec::new();
                };
                let press = TaskPress::Pick {
                    serial: list.serial,
                    index: index as u32,
                };
                self.palette.close();
                return self.act_on(replica, SHELL, Action::ProjectTask(press, self.task_size()));
            }
            if let Some(agents) = &open.agents {
                let Some(Entry::Agent(index)) = open.current() else {
                    return Vec::new();
                };
                let id = agents[index].0;
                self.palette.close();
                if replica
                    .shell
                    .programs
                    .iter()
                    .any(|p| p.id == id && super::program::drawn_as_agent(p) && !p.exited)
                {
                    self.side.bring();
                    self.side.active = Some(id);
                } else {
                    self.said = Some("That agent has stopped".into());
                }
                return Vec::new();
            }
            if let Some(pictures) = &open.pictures {
                let Some(Entry::Picture(index)) = open.current() else {
                    return Vec::new();
                };
                let name = pictures.files[index].clone();
                self.palette.close();
                // The page's bar asked, whatever comment is being written beside it.
                if let Some(page) = self.picture_for.take() {
                    if self.page_in_use(replica) == Some(page) {
                        return self.page_picture(replica, &name);
                    }
                    self.said = Some("The page changed. Picture not inserted".into());
                    return Vec::new();
                }
                if self.comments.todo.is_some() {
                    self.todo_picture(&name, measure);
                    return Vec::new();
                }
                return self.attach_project_picture(replica, name);
            }
        }
        let Some(command) = self.palette.picked() else {
            return Vec::new();
        };
        if matches!(command, Command::ApprovePlan | Command::SendBackPlan)
            && !self.plan.same_choice()
        {
            self.said = Some("The plan changed. Check it again".into());
            return Vec::new();
        }
        // An unrelated palette action can move the primary independently.
        if super::carets::command(command).is_none() {
            self.clear_carets();
        }
        self.run_command(replica, command).unwrap_or_default()
    }

    /// Does a command the palette lists, picked there or by its key: here what's the
    /// window's, else sent to the server. None for one a state window doesn't list.
    pub(super) fn run_command(
        &mut self,
        replica: &mut Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        if matches!(
            command,
            Command::QuickOpen | Command::GoToSymbol | Command::GoToWorkspaceSymbol
        ) {
            return self.open_quick(replica, command);
        }
        if let Some(out) = self.uncover_sidebar(command) {
            return Some(out);
        }
        if let Command::Format(format) = command
            && self.over().is_none()
            && let Some(out) = self.page_format(replica, format)
        {
            return Some(out);
        }
        if command == Command::FindInFile && self.looks_at().is_some() {
            return Some(self.open_find(replica));
        }
        if let Some(out) = self.notebook_command(replica, command, false) {
            return Some(out);
        }
        if on_panes(command) {
            if !on_side(command)
                && let Some(out) = self.kept_from_file(replica, command)
            {
                return Some(out);
            }
            return self.pane_command(replica, command);
        }
        if command == Command::GoToLine {
            return self.key_command(replica, command);
        }
        if matches!(command, Command::MergeAgentWork | Command::DiscardAgentWork) {
            return Some(self.settle_branch_work(replica, command == Command::MergeAgentWork));
        }
        if super::folds::command(command) {
            return Some((self.kept_from_file(replica, command)).unwrap_or_else(|| {
                self.run_fold(replica, command);
                Vec::new()
            }));
        }
        if matches!(command, Command::AcceptProposal | Command::RejectProposal) {
            return Some(self.answer_proposal(replica, command == Command::AcceptProposal));
        }
        if matches!(
            command,
            Command::ZoomIn | Command::ZoomOut | Command::ResetZoom
        ) {
            self.zoom(replica, command);
            return Some(Vec::new());
        }
        if command == Command::OpenInBrowser {
            return Some(
                (self.kept_from_file(replica, command))
                    .unwrap_or_else(|| self.open_in_browser(replica)),
            );
        }
        if command == Command::CloseDock {
            self.side.put_away();
            return Some(Vec::new());
        }
        // Shows and hides the side pane, as on frames.
        if command == Command::ShowAgents {
            return Some(self.toggle_side(replica));
        }
        if command == Command::ShowAgentTask {
            return Some(self.show_task(replica));
        }
        if command == Command::ShowMachine
            && self.foot.framed
            && replica.minor >= cellix_wire::state::MACHINE_SINCE
        {
            return Some(self.show_machine(replica));
        }
        if layered(command) && self.foot.framed && replica.minor >= cellix_wire::LAYER_SINCE {
            let name = crate::commands::id_of(command).unwrap_or_default();
            let action = Action::Command(name.into());
            return Some(self.act_on(replica, SHELL, action));
        }
        let mut beside = Vec::new();
        if command == Command::OpenDiff {
            // Review takes the place of a page in front of it, as on frames.
            if matches!(
                self.over(),
                Some(super::Over::Settings | super::Over::Compass | super::Over::Setup)
            ) {
                if self.review.id.is_some() {
                    return Some(self.leave_page(replica));
                }
                self.review.over = self.over();
            }
            self.source.beside = false;
            beside.extend(self.source_beside_review(replica));
        }
        if command == Command::Commit && replica.minor >= cellix_wire::source::SINCE {
            if self.review.id.is_some() {
                let out = self.act_on(
                    replica,
                    cellix_wire::state::SHELL,
                    cellix_wire::state::Action::AskCommit,
                );
                self.source.asking = Some(self.serial);
                return Some(out);
            }
            if self.source.shown && !self.tree_hidden {
                self.source.view.focused = true;
                return Some(Vec::new());
            }
            self.drawer_over_page();
            let out = self.show_source(replica, false);
            self.source.view.focused = true;
            return Some(out);
        }
        if matches!(command, Command::ShowSourceControl | Command::ShowHistory)
            && replica.minor >= cellix_wire::source::SINCE
        {
            self.drawer_over_page();
            return Some(self.show_source(replica, command == Command::ShowHistory));
        }
        if command == Command::ToggleSidebar {
            self.project.panel.focus = None;
            self.project.target = None;
            // A compact window starts with no tree even when it was
            // never explicitly hidden. Show it on the very first press.
            self.tree_hidden = self.layout().tree.is_some();
            self.sidebar_drawer = self.needs_drawer() && !self.tree_hidden;
            self.lay_out();
            return Some(self.watch_source(replica));
        }
        if matches!(
            command,
            Command::RunTask | Command::RunBuildTask | Command::RerunLastTask
        ) {
            if replica.minor < PROJECT_TASKS_SINCE {
                self.said = Some("Update the server to run project commands".into());
                return Some(Vec::new());
            }
            let press = match command {
                Command::RunBuildTask => TaskPress::Build,
                Command::RerunLastTask => TaskPress::Rerun,
                _ => TaskPress::List,
            };
            let out = self.act_on(replica, SHELL, Action::ProjectTask(press, self.task_size()));
            self.palette.open = Some(Open {
                tasks: Some(TaskList {
                    serial: self.serial,
                    builds: press == TaskPress::Build,
                    rows: Vec::new(),
                }),
                ..Default::default()
            });
            return Some(out);
        }
        if command == Command::OpenTodoList && replica.minor >= cellix_wire::state::TODO_LINKS_SINCE
        {
            self.palette.open = Some(Open {
                todo_choices: Some(Vec::new()),
                ..Default::default()
            });
            self.fill_todo_picker();
            return Some(self.watch_todos(replica));
        }
        if let Some(out) = self.folder_command(replica, command) {
            return Some(out);
        }
        if let Some(out) = self.branch_command(replica, command) {
            return Some(out);
        }
        if let Some(out) = self.turns_command(replica, command) {
            return Some(out);
        }
        if let Some(out) = self.name_command(replica, command) {
            return Some(out);
        }
        if git::command(command) && replica.minor >= cellix_wire::git::SINCE {
            return Some(self.git_command(replica, command));
        }
        if let Some(out) = self.start_command(replica, command) {
            return Some(out);
        }
        if command == Command::OpenRecent {
            if replica.minor < RECENT_SINCE {
                self.said = Some("Update the server to open recent folders and files".into());
                return Some(Vec::new());
            }
            let out = self.act_on(replica, SHELL, Action::OpenRecent(RecentPress::List));
            self.palette.open = Some(Open {
                recent: Some(RecentList {
                    serial: self.serial,
                    rows: Vec::new(),
                }),
                ..Default::default()
            });
            return Some(out);
        }
        if command == Command::ListAgents && replica.minor >= cellix_wire::agents_list::SINCE {
            return Some(self.toggle_agents(replica));
        }
        if command == Command::ListAgents {
            let agents: Vec<_> = replica
                .shell
                .programs
                .iter()
                .filter(|p| super::program::drawn_as_agent(p) && !p.exited && !p.task)
                .map(|p| (p.id, p.whole.clone()))
                .collect();
            let items = (0..agents.len()).map(Entry::Agent).collect();
            self.palette.open = Some(Open {
                agents: Some(agents),
                items,
                ..Open::default()
            });
            self.palette.open.as_mut().unwrap().filter();
            return Some(Vec::new());
        }
        if command == Command::NewWorktree && replica.minor >= cellix_wire::state::WORKTREE_SINCE {
            return Some(self.new_worktree(replica));
        }
        if command == Command::ReviewWith && replica.minor >= cellix_wire::state::REVIEW_WITH_SINCE
        {
            return Some(self.ask_reviewers(replica));
        }
        if let Some(out) = self.explorer_command(replica, command) {
            return Some(out);
        }
        if let Some(step) = super::carets::track_command(command, self.tracking(replica))
            && replica.minor >= cellix_wire::state::TRACKING_SINCE
        {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(self.caret_step(replica, step));
        }
        if let Some(step) = super::carets::command(command)
            && replica.minor >= cellix_wire::state::CARETS_SINCE
        {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(self.caret_step(replica, step));
        }
        if matches!(command, Command::FindInProject | Command::ReplaceInProject) {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(self.show_project(replica, command == Command::ReplaceInProject));
        }
        if command == Command::GoToDefinition
            && replica.minor >= cellix_wire::state::DEFINITION_SINCE
        {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(self.ask_definition(replica));
        }
        if super::language::command(command) && replica.minor >= cellix_wire::state::LANGUAGE_SINCE
        {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(self.language_command(replica, command));
        }
        if matches!(command, Command::CheckReview | Command::SendToAgent)
            && replica.minor >= cellix_wire::comments::SEND_SINCE
        {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(self.delivery_command(replica, command == Command::SendToAgent));
        }
        if command == Command::ReviewRemoteDoc {
            self.ask_remote(replica);
            return Some(Vec::new());
        }
        if command == Command::AskAgent && replica.minor >= cellix_wire::ask::SINCE {
            return Some(self.open_ask(replica));
        }
        if matches!(
            command,
            Command::CommentPage
                | Command::AskPage
                | Command::NextComment
                | Command::PreviousComment
                | Command::AnchorNext
                | Command::AnchorPrevious
        ) {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            return Some(match command {
                Command::CommentPage => self.comment_on_page(replica),
                Command::AskPage => self.open_ask_page(replica, true),
                Command::NextComment | Command::PreviousComment => {
                    self.step_comment(replica, command == Command::NextComment)
                }
                _ => {
                    self.step_mark(command == Command::AnchorNext);
                    Vec::new()
                }
            });
        }
        if command == Command::AddComment {
            return Some(self.add_comment(replica));
        }
        if command == Command::ShowComments && replica.minor >= cellix_wire::comments::SINCE {
            self.toggle_comments(replica);
            return Some(self.watch_comment_pictures(replica));
        }
        if self.terminal_compass(replica) && super::compass::command(command) {
            return Some(self.compass_command(replica, command));
        }
        if command == Command::ShowCompass && replica.compass.is_some() {
            // Show is idempotent. Only the status button toggles the page.
            return Some(if self.compass.is_open() {
                Vec::new()
            } else {
                self.press_compass_button(replica)
            });
        }
        if command == Command::ShowAgentContext && replica.minor >= cellix_wire::context::SINCE {
            return Some(self.show_agent_context(replica));
        }
        if command == Command::ShowOutline && replica.minor >= cellix_wire::state::OUTLINE_SINCE {
            self.drawer_over_page();
            return Some(self.show_outline(replica));
        }
        if command == Command::ShowBrowser {
            return self.show_browser(replica);
        }
        if command == Command::TogglePanel {
            return Some(self.toggle_side(replica));
        }
        if command == Command::ShowTodos && replica.minor >= cellix_wire::state::TODOS_SINCE {
            self.drawer_over_page();
            return Some(self.show_todos(replica));
        }
        if command == Command::ShowPorts && replica.minor >= cellix_wire::state::PORTS_SINCE {
            return Some(self.toggle_ports(replica));
        }
        if matches!(command, Command::ApprovePlan | Command::SendBackPlan)
            && replica.minor >= cellix_wire::state::PLAN_SINCE
        {
            return Some(self.plan_command(replica, command == Command::ApprovePlan));
        }
        if command == Command::UndoTurn && replica.minor >= cellix_wire::task::SINCE {
            let act = Action::Command(id_of(command)?.into());
            return Some(self.act_on(replica, SHELL, act));
        }
        if command == Command::ShowInPdf && replica.minor >= cellix_wire::synctex::SINCE {
            let file = self.file()?;
            let line = self.panes[self.focus].view().caret.0 + 1;
            let at = cellix_wire::synctex::Press::Line(line);
            return Some(self.act_on(replica, file, Action::Synctex(at)));
        }
        if matches!(
            command,
            Command::BuildPdf | Command::ExportPdf | Command::ExportWord
        ) && replica.minor >= cellix_wire::task::SINCE
        {
            if let Some(out) = self.kept_from_file(replica, command) {
                return Some(out);
            }
            let file = self.file()?;
            return Some(self.act_on(replica, file, Action::Command(id_of(command)?.into())));
        }
        if on_layout(command) && replica.minor < cellix_wire::state::WRAP_SINCE {
            return None;
        }
        let review = replica.minor >= REVIEW_SINCE;
        if !offered(
            command,
            replica.minor >= SETTINGS_MINOR,
            review,
            replica.minor >= cellix_wire::state::SETUP_SINCE,
        ) {
            return None;
        }
        if let Some(out) = self.kept_from_file(replica, command) {
            return Some(out);
        }
        Some(match command {
            Command::FindInFile => self.open_find(replica),
            Command::ReplaceInFile => self.open_replace(replica),
            Command::SelectAll => {
                match self.file().map(|id| self.shown(replica, id)) {
                    Some(Some(doc)) if doc.known => self.panes[self.focus].select_all(&doc),
                    // Its head isn't here yet: Select All waits for it, as typing does.
                    Some(_) => self.blocked = true,
                    None => {}
                }
                Vec::new()
            }
            Command::NextTab | Command::PreviousTab => {
                let by = if command == Command::NextTab { 1 } else { -1 };
                if self.step_past_task(by).is_some() {
                    return Some(Vec::new());
                }
                let next = self.chrome.step(self.active(), by);
                self.pick(next.or(self.active()));
                Vec::new()
            }
            _ => match id_of(command) {
                Some(id) => {
                    let target = if on_workspace(command)
                        || on_machine(command)
                        || (says(command) && runs(command) == Runs::Workspace)
                        || on_window(command)
                        || on_review(command)
                    {
                        SHELL
                    } else {
                        self.file().unwrap_or(SHELL)
                    };
                    let mut out = beside;
                    out.extend(self.act_on(replica, target, Action::Command(id.into())));
                    if crate::commands::on_setup(command) {
                        self.opening_setup = Some((self.serial, String::new()));
                        self.side.focused = false;
                    }
                    out
                }
                None => Vec::new(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the palette lists, the window does itself or the server's table lets through: one
    /// listed that the server refuses would be a row that never works.
    #[test]
    fn the_server_takes_every_command_a_state_window_lists() {
        use Command::*;
        for (title, command) in COMMANDS
            .iter()
            .filter(|(_, c)| offered(*c, true, true, true))
        {
            let itself = matches!(
                command,
                FindInFile
                    | ReplaceInFile
                    | SelectAll
                    | NextTab
                    | PreviousTab
                    | TogglePanel
                    | ShowAgents
                    | CloseDock
                    | OpenInBrowser
                    | CommentPage
                    | AskPage
                    | NextComment
                    | PreviousComment
                    | AnchorNext
                    | AnchorPrevious
                    | ZoomIn
                    | ZoomOut
                    | ResetZoom
            ) || on_panes(*command)
                || on_notebook(*command);
            let runs = runs(*command);
            // Answered on the page that shows it, never by name alone.
            if matches!(command, AcceptProposal | RejectProposal) {
                assert_eq!(runs, Runs::Unseen, "{title}");
                continue;
            }
            assert_eq!(itself, runs == Runs::Nowhere, "{title}");
            assert_ne!(runs, Runs::Unseen, "{title}");
        }
    }
}
