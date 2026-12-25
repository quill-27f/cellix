//! Input events and the commands they map to. Editing modes are key maps over the same
//! commands, so views never depend on which mode is active.

mod keymap;
mod vim;

pub use keymap::simple_keymap;
pub use vim::{Vim, VimAction, VimMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Esc,
    Left,
    Right,
    Up,
    Down,
    Home,
    /// Command+Left goes straight to column zero, even on an indented line.
    LineStart,
    End,
    PageUp,
    PageDown,
    F(u8),
    /// A digit 1 to 9 pressed with Control, as the terminal reported it: the Kitty keyboard
    /// protocol or CSI u, or a window's own keys. Legacy terminals send the control bytes for
    /// some of those (Ctrl+3 is Esc, Ctrl+4 and Ctrl+7 are Ctrl+\ and Ctrl+/), which keep
    /// their meaning and arrive as other keys, so this is never made from them.
    Number(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
}

impl KeyEvent {
    pub fn plain(key: Key) -> Self {
        Self {
            key,
            mods: Mods::default(),
        }
    }

    /// Interpret Command before it becomes indistinguishable from Control.
    /// The rest of the shortcuts share their Control bindings.
    pub fn with_command(mut self) -> Self {
        match (self.mods.alt || self.mods.ctrl, self.key) {
            (false, Key::Left) => self.key = Key::LineStart,
            (false, Key::Right) => self.key = Key::End,
            (false, Key::Up | Key::Down) => {
                self.mods.ctrl = true;
                self.key = if self.key == Key::Up {
                    Key::Home
                } else {
                    Key::End
                };
            }
            (false, Key::Backspace) if !self.mods.shift => return Self::ctrl('u'),
            _ => self.mods.ctrl = true,
        }
        self
    }

    pub fn ctrl(c: char) -> Self {
        Self {
            key: Key::Char(c),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Left,
    Middle,
    Right,
    Up,
    Drag,
    /// The pointer moved with no button held.
    Move,
    ScrollUp,
    ScrollDown,
    /// The wheel tipped sideways, or a trackpad moving across. Only what can move sideways
    /// uses these: elsewhere a trackpad's drift as it scrolls down would jitter the view.
    ScrollLeft,
    ScrollRight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseEvent {
    pub kind: MouseKind,
    pub x: u16,
    pub y: u16,
    /// `x` with the fraction of a cell, where the terminal reports pixels. Proportional
    /// text needs this: a cell can hold two thin letters.
    pub fine_x: f32,
    /// `y` with the fraction of a row, the same way. Without pixels it's the row's middle,
    /// so something painted a little past its row is only hit there on its own row.
    pub fine_y: f32,
    pub mods: Mods,
}

impl MouseEvent {
    /// Where the pointer is, in columns and rows with their fractions.
    pub fn at(&self) -> (f32, f32) {
        (self.fine_x, self.fine_y)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Paste(String),
    Resize(u16, u16),
    /// Periodic wake-up for background work such as checking files on disk.
    Tick,
}

/// Markdown formatting, as the page's toolbar offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Bold,
    Italic,
    Code,
    Heading,
    Bullet,
    Task,
    Quote,
    Strikethrough,
    /// Takes a line's heading, list or quote marker away.
    PlainText,
    CodeBlock,
    Table,
    Numbered,
    /// A heading of this level, or plain text at zero.
    Level(u8),
    /// A line across the page.
    Rule,
    Link,
}

/// Anything the user can ask for. Each entry is also a command-palette item unless it
/// needs arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    Move(Direction, bool),
    Newline,
    /// Types one character, as a key would.
    Type(char),
    Indent,
    Outdent,
    DeleteBackward,
    DeleteForward,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    SelectNextMatch,
    Save,
    CloseTab,
    NextTab,
    PreviousTab,
    /// Shows the focused pane's tab with this number, 1 to 8, or its last tab for 9.
    ShowTab(u8),
    SplitPane,
    FocusNextPane,
    ToggleSidebar,
    QuickOpen,
    /// Quick Open with `@` typed: the file's symbols, grouped by kind.
    GoToSymbol,
    /// Quick Open with `#` typed: symbols across the workspace, from every running server.
    GoToWorkspaceSymbol,
    CommandPalette,
    /// The menu a right click opens, where the caret is: Shift+F10, as in VS Code.
    ShowContextMenu,
    FindInProject,
    OpenDiff,
    AddComment,
    /// Writes a comment on what's selected and sends it to the agent as it's written.
    AskAgent,
    BlameLine,
    ReplaceInProject,
    MarkdownPreview,
    OpenInBrowser,
    /// Moves the keyboard between the file and the side pane.
    FocusAgent,
    /// Builds the paper in view, and shows the PDF.
    BuildPdf,
    /// Writes the document as a PDF beside it.
    ExportPdf,
    /// Writes a Markdown document as an editable Word file beside it, its tracked changes kept
    /// as Word's own revisions.
    ExportWord,
    /// The plan in review against the version before it, as suggestions.
    ComparePlanVersions,
    /// Scrolls the PDF to the line the caret is on.
    ShowInPdf,
    /// The side pane, or the editor in front, takes the window, or gives it back.
    MaximizePane,
    MaximizeEditor,
    /// Wraps long lines of code at the pane's width, or stops: Alt+Z.
    ToggleWordWrap,
    /// Folds the region the caret is in, or opens the fold: Ctrl+Shift+[ and ].
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
    ToggleComment,
    MoveLineUp,
    MoveLineDown,
    DuplicateLine,
    /// VS Code's Ctrl+Shift+K.
    DeleteLine,
    /// A new line below this one, or above, without splitting it: Ctrl+Enter, Ctrl+Shift+Enter.
    InsertLineBelow,
    InsertLineAbove,
    /// Every place the selection or word appears, as cursors: Ctrl+Shift+L.
    SelectAllMatches,
    /// A cursor on the line above or below as well: Ctrl+Alt+Up and Down.
    AddCursorAbove,
    AddCursorBelow,
    /// The next suggestion in the document, or the one before: Alt+F5, Shift+Alt+F5.
    NextChange,
    PreviousChange,
    /// The next comment on the file in view, or the one before, its words selected and its
    /// card lit: no key of its own, as VS Code's Next Comment Thread has none.
    NextComment,
    PreviousComment,
    /// The Comments pane's Check My Review, from the palette.
    CheckReview,
    /// The next problem in the file, or the one before: F8, Shift+F8.
    NextProblem,
    PreviousProblem,
    GoToLine,
    DeleteWordLeft,
    DeleteWordRight,
    DeleteToLineStart,
    DeleteToLineEnd,
    FindInFile,
    /// Find with the replace row open.
    ReplaceInFile,
    Format(Format),
    SendToAgent,
    /// Every comment kept, as Markdown on the clipboard, a file and a kind at a time.
    CopyReview,
    /// The same, written to a file in the project, which then opens.
    SaveReview,
    /// The file chosen in the Explorer, for pasting into a folder.
    CopyFile,
    /// The same, and taken away once its copy is written.
    CutFile,
    /// Pastes the Explorer's copied file into the folder chosen there.
    PasteFiles,
    /// Sends the file chosen in the Explorer to the terminal, through kitty's file transfer.
    SaveToLocal,
    /// Asks the terminal for a file on its own machine, into the folder chosen in the Explorer.
    ReceiveFiles,
    MentionSelection,
    AcceptProposal,
    RejectProposal,
    ApprovePlan,
    SendBackPlan,
    ShowAgents,
    CloseDock,
    /// Shows the side pane with what it showed last, or puts it away.
    TogglePanel,
    /// Starts the workspace's server again from the Cellix installed now, keeping unsaved
    /// edits and running agents: its windows follow it.
    RestartServer,
    /// Asks about unsaved edits kept for this folder that Cellix couldn't prove were made on it,
    /// set aside until the person chooses (#107).
    PutBackKeptEdits,
    /// Shows the document's headings in the sidebar.
    ShowOutline,
    /// Shows what's changed, to stage and commit, in the sidebar.
    ShowSourceControl,
    /// Shows what an agent works from in the sidebar: its instructions, skills, hooks and
    /// what its session read.
    ShowAgentContext,
    /// Shows the workspace's shared to-dos in the sidebar: what agents and the person have
    /// left to do.
    ShowTodos,
    /// Lists the to-dos to open one's dialog, for the keyboard.
    OpenTodoList,
    /// Shows Compass in the sidebar: where this workspace's project stands.
    ShowCompass,
    /// Opens the layer above the workspaces on All projects, or puts it away.
    CompassAllProjects,
    /// Tracks this workspace in Compass, and stops tracking it.
    CompassTrack,
    CompassUntrack,
    /// Starts an agent reading this workspace's history for the reasons nobody recorded,
    /// tracking it first where it isn't.
    CompassCatchUp,
    /// Ask Compass a question about this project, on its Brief.
    CompassAsk,
    /// Ask Compass why the file in front is as it is.
    CompassWhyFile,
    /// Opens the project harness survey in this workspace.
    SetupProjectHarness,
    ManageProjectHarness,
    TogglePageLineNumbers,
    /// The file's words larger, smaller, or back to their own size, in this tab only.
    ZoomIn,
    ZoomOut,
    ResetZoom,
    /// Everything Cellix draws a step larger, smaller, or at the terminal's own size: Settings'
    /// Interface size, for the whole machine.
    LargerInterface,
    SmallerInterface,
    ResetInterfaceSize,
    AdoptProjectHarness,
    /// Brings a terminal up in the pane, starting one if there is none, or puts it away.
    ToggleTerminal,
    /// Starts another terminal in the pane.
    NewTerminal,
    /// Brings the comments up in the pane, or puts them away.
    ShowComments,
    /// Opens the layer above the workspaces on Notifications, what waits for the person in
    /// every workspace, or puts it away.
    ShowInbox,
    /// The layer's Machine tab: how busy this machine is, and whose work it is.
    ShowMachine,
    /// Opens the layer above the workspaces on Workspaces, every one on the machine, or puts
    /// it away.
    ShowWorkspaces,
    /// Brings the pane's browser up, or starts one, or puts it away.
    ShowBrowser,
    /// Brings the list of ports in the pane up, or puts it away: those the workspace's programs
    /// listen on, and those forwarded to this computer.
    ShowPorts,
    /// Brings the list of agents up in the pane, or puts it away.
    ListAgents,
    /// Runs the notebook cell the caret is in.
    RunCell,
    /// Clears what every cell printed.
    ClearOutputs,
    RunAllCells,
    /// Stops what the notebook's kernel is doing.
    InterruptKernel,
    /// Starts the notebook's kernel again, forgetting what it held.
    RestartKernel,
    /// Opens the guide to getting started.
    ShowGuide,
    /// Brings VS Code's settings and keybindings across.
    ImportVsCode,
    /// Makes the document-review exercise fresh and opens it as a workspace.
    TryReview,
    /// Opens the document in front's Notes entry, one per document, kept outside it.
    DocumentNotes,
    /// Comments on the page in view of a PDF, for the keyboard: the passage's place is kept
    /// with the comment, as a drag's is.
    CommentPage,
    /// Asks the chosen agent about the PDF page in front, its words the only material.
    AskPage,
    /// Steps to the next or previous comment's place on the PDF in front, wrapping.
    AnchorNext,
    AnchorPrevious,
    /// Starts a new document.
    NewDocument,
    /// Keeps typing in this document as suggested changes.
    ToggleTracking,
    AcceptChange,
    RejectChange,
    /// Turns spelling and grammar checks on or off.
    ToggleSpelling,
    AcceptAllChanges,
    RejectAllChanges,
    ReviewPreviousTurn,
    /// Starts an agent reviewing the changes, from a menu of the agents.
    ReviewWith,
    /// Has the reviewer read what a commit or a push would take, in one press.
    ReviewPass,
    /// Opens Review on the oldest agent turn that waits for the person's review.
    ReviewWaiting,
    /// Merges the work of the agent Review shows, from its worktree, into the project's branch.
    MergeAgentWork,
    /// Throws away the worktree and branch of the agent Review shows, after asking.
    DiscardAgentWork,

    /// Asks for a link to a doc that lives elsewhere, to read through the agent and review.
    ReviewRemoteDoc,
    UndoTurn,
    /// The Task page: the agent work here as a timeline.
    ShowAgentTask,
    Commit,
    OpenClaude,
    OpenCodex,
    /// Moves to the next workspace in the bar along the bottom.
    NextWorkspace,
    PreviousWorkspace,
    /// Opens another folder beside this one, as a workspace of its own.
    OpenWorkspace,
    OpenGemini,
    /// Makes a worktree beside the project for an agent, and opens it as a workspace.
    NewWorktree,
    /// Opens the transcript of the agent in the side pane as a page.
    OpenTranscript,
    /// Reads every turn of a chat whose page holds only its last bytes, so Find can look
    /// through the turns before them.
    ShowAllTurns,
    /// Finds words in every turn of a chat's own file, in bounded reads that Esc can stop.
    FindAllTurns,
    /// Names the side pane's tab in front, over what its program calls it.
    RenamePaneTab,
    SplitSideRight,
    SplitSideDown,
    ZoomSplit,
    LayoutMenu,
    Layout(usize),
    SaveLayout,
    ManageLayouts,
    NextLayout,
    PreviousLayout,
    OpenSettings,
    SwitchBranch,
    /// Folders and files opened lately, to open again.
    OpenRecent,
    /// The project's tasks, to run one in the side pane: VS Code's Run Task.
    RunTask,
    /// The default build task: Ctrl+Shift+B.
    RunBuildTask,
    RerunLastTask,
    GoToDefinition,
    /// The language server's fixes and refactors at the caret: Ctrl+. in VS Code.
    QuickFix,
    /// What the language server says about the symbol at the caret.
    ShowHover,
    /// Back to where the last jump left from, as VS Code's Go Back and Vim's Ctrl+O.
    GoBack,
    GoForward,
    GoToReferences,
    FormatDocument,
    Complete,
    RenameSymbol,
    /// Selects this many whole lines from the cursor.
    SelectLines(usize),
    /// Pastes after the cursor, or below it for a copied line.
    PasteLine,
    /// Git: puts the changes aside, with untracked files too, or only what's staged.
    Stash,
    StashUntracked,
    StashStaged,
    /// Brings the newest stash back and drops it.
    PopStash,
    /// Picks a stash to apply, pop or drop.
    ApplyStash,
    PickStashToPop,
    DropStash,
    /// Compares the file in view with a branch, a commit or the clipboard.
    CompareWith,
    /// The repository's commits, drawn as a graph.
    ShowHistory,
    /// The commits that changed the file in view.
    FileHistory,
    /// Settles the conflict at the caret, keeping one side or both.
    AcceptCurrent,
    AcceptIncoming,
    AcceptBoth,
    /// The conflict at the caret, its two sides in the diff.
    CompareConflict,
    NextConflict,
    PreviousConflict,
    /// Gives up the merge, rebase, cherry-pick or revert under way.
    AbortMerge,
    Cancel,
    Quit,
}

/// A cursor movement, independent of the rope model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    /// Column zero, where `LineStart` stops at the indent first.
    LineColumnZero,
    LineEnd,
    Top,
    Bottom,
    PageUp,
    PageDown,
    /// The start of the next word, as Vim's `w`.
    NextWordStart,
    /// To a character on the line: forward or back, and stopping just before it.
    FindChar(char, bool, bool),
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
