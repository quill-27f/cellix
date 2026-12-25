//! What a client can offer before checking anything about the open file,
//! the server or the programs installed beside it.
use cellix_input::Command;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Client {
    Desktop { browser: bool },
    Pixel,
    Cell,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Feature {
    Shared,
    WorkspaceList,
    BrowserPane,
    BrowserInstall,
    OpenPage,
    TextSize,
    RowHeight,
    SmoothScroll,
    FileZoom,
    Pictures,
    Clipboard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Support {
    /// The client uses the shared component.
    Shared,
    /// Handled by the client, for example WebKit or the clipboard.
    Native,
    /// Available through Desktop's workspace list, outside the editor.
    WorkspaceSwitcher,
    /// Open a link or a document outside Cellix.
    SystemBrowser,
    /// Keep a keyboard explanation and omit the unavailable action from pickers.
    Unavailable(&'static str),
}

const EXTERNAL: &str = "No graphics. Open a link in the system browser.";
const ZOOM: &str = "Use the terminal's own zoom";
const PICTURE: &str = "View in Desktop or a pixel terminal.";
const NO_WEBKIT: &str = "No built-in browser. Open a link in the system browser.";

impl Feature {
    /// Each row declares Desktop, the pixel terminal and the cell terminal,
    /// in that order. Commands with no special client dependency all use
    /// the editor, including search, editing, review, agents and shells.
    pub const fn support(self, client: Client) -> Support {
        use Support::{Native, Shared, SystemBrowser, Unavailable};
        let row = match self {
            Self::Shared => [Shared, Shared, Shared],
            Self::WorkspaceList => [Support::WorkspaceSwitcher, Shared, Shared],
            Self::BrowserPane => [Native, Shared, Unavailable(EXTERNAL)],
            Self::BrowserInstall => [Native, Shared, Unavailable(EXTERNAL)],
            Self::OpenPage => [Native, Shared, SystemBrowser],
            Self::TextSize | Self::FileZoom => [Shared, Shared, Unavailable(ZOOM)],
            Self::RowHeight => [
                Shared,
                Shared,
                Unavailable("Change line spacing in your terminal."),
            ],
            Self::SmoothScroll => [
                Shared,
                Shared,
                Unavailable("This terminal scrolls by whole lines."),
            ],
            Self::Pictures => [Shared, Shared, Unavailable(PICTURE)],
            Self::Clipboard => [Native, Shared, Shared],
        };
        match client {
            Client::Desktop { browser: false } => match self {
                Self::BrowserPane | Self::BrowserInstall => Unavailable(NO_WEBKIT),
                Self::OpenPage => SystemBrowser,
                _ => row[0],
            },
            Client::Desktop { browser: true } => row[0],
            Client::Pixel => row[1],
            Client::Cell => row[2],
        }
    }
}

impl Client {
    pub fn command(self, command: Command) -> Support {
        use Command as C;
        let feature = match command {
            C::ShowWorkspaces
            | C::OpenWorkspace
            | C::NextWorkspace
            | C::PreviousWorkspace
            | C::CompassAllProjects => Feature::WorkspaceList,
            C::ShowBrowser => Feature::BrowserPane,
            C::OpenInBrowser => Feature::OpenPage,
            C::LargerInterface | C::SmallerInterface | C::ResetInterfaceSize => Feature::TextSize,
            C::ZoomIn | C::ZoomOut | C::ResetZoom => Feature::FileZoom,
            C::Copy | C::Cut | C::Paste => Feature::Clipboard,
            // New commands must choose a client policy before they compile.
            C::Move(..)
            | C::Newline
            | C::Type(..)
            | C::Indent
            | C::Outdent
            | C::DeleteBackward
            | C::DeleteForward
            | C::Undo
            | C::Redo
            | C::SelectAll
            | C::SelectNextMatch
            | C::Save
            | C::CloseTab
            | C::NextTab
            | C::PreviousTab
            | C::ShowTab(_)
            | C::SplitPane
            | C::FocusNextPane
            | C::ToggleSidebar
            | C::QuickOpen
            | C::GoToSymbol
            | C::GoToWorkspaceSymbol
            | C::CommandPalette
            | C::ShowContextMenu
            | C::FindInProject
            | C::OpenDiff
            | C::AddComment
            | C::AskAgent
            | C::BlameLine
            | C::ReplaceInProject
            | C::MarkdownPreview
            | C::FocusAgent
            | C::BuildPdf
            | C::ExportPdf
            | C::ExportWord
            | C::ComparePlanVersions
            | C::ShowInPdf
            | C::MaximizePane
            | C::MaximizeEditor
            | C::ToggleWordWrap
            | C::Fold
            | C::Unfold
            | C::FoldAll
            | C::UnfoldAll
            | C::ToggleComment
            | C::MoveLineUp
            | C::MoveLineDown
            | C::DuplicateLine
            | C::DeleteLine
            | C::InsertLineBelow
            | C::InsertLineAbove
            | C::SelectAllMatches
            | C::AddCursorAbove
            | C::AddCursorBelow
            | C::NextChange
            | C::PreviousChange
            | C::NextComment
            | C::PreviousComment
            | C::CheckReview
            | C::NextProblem
            | C::PreviousProblem
            | C::GoToLine
            | C::DeleteWordLeft
            | C::DeleteWordRight
            | C::DeleteToLineStart
            | C::DeleteToLineEnd
            | C::FindInFile
            | C::ReplaceInFile
            | C::Format(..)
            | C::SendToAgent
            | C::CopyReview
            | C::SaveReview
            | C::CopyFile
            | C::CutFile
            | C::PasteFiles
            | C::SaveToLocal
            | C::ReceiveFiles
            | C::MentionSelection
            | C::AcceptProposal
            | C::RejectProposal
            | C::ApprovePlan
            | C::SendBackPlan
            | C::ShowAgents
            | C::CloseDock
            | C::TogglePanel
            | C::RestartServer
            | C::PutBackKeptEdits
            | C::ShowOutline
            | C::ShowSourceControl
            | C::ShowAgentContext
            | C::ShowPorts
            | C::ShowTodos
            | C::OpenTodoList
            | C::ShowCompass
            | C::CompassTrack
            | C::CompassUntrack
            | C::CompassCatchUp
            | C::CompassAsk
            | C::CompassWhyFile
            | C::SetupProjectHarness
            | C::ManageProjectHarness
            | C::TogglePageLineNumbers
            | C::AdoptProjectHarness
            | C::ToggleTerminal
            | C::NewTerminal
            | C::ShowComments
            | C::ShowInbox
            | C::ShowMachine
            | C::ListAgents
            | C::RunCell
            | C::ClearOutputs
            | C::RunAllCells
            | C::InterruptKernel
            | C::RestartKernel
            | C::ShowGuide
            | C::ImportVsCode
            | C::TryReview
            | C::DocumentNotes
            | C::CommentPage
            | C::AskPage
            | C::AnchorNext
            | C::AnchorPrevious
            | C::NewDocument
            | C::ToggleTracking
            | C::AcceptChange
            | C::RejectChange
            | C::ToggleSpelling
            | C::AcceptAllChanges
            | C::RejectAllChanges
            | C::ReviewPreviousTurn
            | C::ReviewWith
            | C::ReviewPass
            | C::ReviewWaiting
            | C::MergeAgentWork
            | C::DiscardAgentWork
            | C::ReviewRemoteDoc
            | C::UndoTurn
            | C::ShowAgentTask
            | C::Commit
            | C::OpenClaude
            | C::OpenCodex
            | C::OpenGemini
            | C::NewWorktree
            | C::OpenTranscript
            | C::ShowAllTurns
            | C::FindAllTurns
            | C::RenamePaneTab
            | C::SplitSideRight
            | C::SplitSideDown
            | C::ZoomSplit
            | C::LayoutMenu
            | C::Layout(..)
            | C::SaveLayout
            | C::ManageLayouts
            | C::NextLayout
            | C::PreviousLayout
            | C::OpenSettings
            | C::SwitchBranch
            | C::OpenRecent
            | C::RunTask
            | C::RunBuildTask
            | C::RerunLastTask
            | C::GoToDefinition
            | C::QuickFix
            | C::ShowHover
            | C::GoBack
            | C::GoForward
            | C::GoToReferences
            | C::FormatDocument
            | C::Complete
            | C::RenameSymbol
            | C::SelectLines(..)
            | C::PasteLine
            | C::Stash
            | C::StashUntracked
            | C::StashStaged
            | C::PopStash
            | C::ApplyStash
            | C::PickStashToPop
            | C::DropStash
            | C::CompareWith
            | C::ShowHistory
            | C::FileHistory
            | C::AcceptCurrent
            | C::AcceptIncoming
            | C::AcceptBoth
            | C::CompareConflict
            | C::NextConflict
            | C::PreviousConflict
            | C::AbortMerge
            | C::Cancel
            | C::Quit => Feature::Shared,
        };
        feature.support(self)
    }
}
