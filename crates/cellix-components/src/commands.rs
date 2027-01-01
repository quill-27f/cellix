//! Stable command names shared by the palette and client keyboards.
use cellix_input::{Command, Format};

/// A command's usual keys, shown beside it.
pub fn keys_of(command: Command) -> Option<&'static str> {
    Some(match command {
        Command::Save => "Ctrl+S",
        Command::Cut => "Ctrl+X",
        Command::Copy => "Ctrl+C",
        Command::Paste => "Ctrl+V",
        Command::CommandPalette => "Ctrl+Shift+P",
        Command::Undo => "Ctrl+Z",
        Command::Redo => "Ctrl+Y",
        Command::SelectAll => "Ctrl+A",
        Command::SelectNextMatch => "Ctrl+D",
        Command::SelectAllMatches => "Ctrl+Shift+L",
        Command::AddCursorAbove => "Ctrl+Alt+Up",
        Command::AddCursorBelow => "Ctrl+Alt+Down",
        Command::CloseTab => "Ctrl+W",
        Command::FindInFile => "Ctrl+F",
        Command::NextLayout => "Ctrl+Alt+L",
        Command::PreviousLayout => "Ctrl+Alt+Shift+L",
        Command::GoBack => "Ctrl+Alt+-",
        Command::ZoomIn => "Ctrl+=",
        Command::ZoomOut => "Ctrl+-",
        Command::ResetZoom => "Ctrl+0",
        Command::QuickFix => "Ctrl+.",
        Command::GoForward => "Ctrl+Shift+-",
        Command::ReplaceInFile => "Ctrl+R",
        Command::FindInProject => "Ctrl+Shift+F",
        Command::OpenDiff => "Ctrl+G",
        Command::ToggleSidebar => "Ctrl+B",
        Command::ToggleComment => "Ctrl+/",
        Command::ToggleWordWrap => "Alt+Z",
        Command::Fold => "Ctrl+Shift+[",
        Command::Unfold => "Ctrl+Shift+]",
        Command::GoToLine => "Ctrl+L",
        Command::GoToDefinition => "F12",
        Command::GoToSymbol => "Ctrl+Shift+O",
        Command::GoToWorkspaceSymbol => "Ctrl+T",
        Command::RunBuildTask => "Ctrl+Shift+B",
        Command::GoToReferences => "Shift+F12",
        Command::FormatDocument => "Alt+Shift+F",
        Command::RenameSymbol => "F2",
        Command::ShowContextMenu => "Shift+F10",
        Command::AddComment => "Alt+C",
        Command::AskAgent => "Alt+A",
        Command::SplitPane => "Ctrl+\\",
        Command::Quit => "Ctrl+Q",
        _ => return None,
    })
}

/// A command's name without its category: "Toggle Sidebar" of "View: Toggle Sidebar".
pub fn bare(title: &str) -> &str {
    title.split_once(": ").map_or(title, |(_, name)| name)
}

/// A command's category: "View" of "View: Toggle Sidebar".
pub fn category(title: &str) -> &str {
    title.split_once(": ").map_or("", |(category, _)| category)
}

/// Whether a saved command name points to this title. Settings and a folder's state can
/// use a name without a category or one the command went by before a rename.
pub fn goes_by(title: &str, name: &str) -> bool {
    let names = |label| label == name || bare(label) == name;
    names(title)
        || title == RUN_PROJECT_COMMAND && command_alias(Command::RunTask).is_some_and(names)
}

pub const RUN_PROJECT_COMMAND: &str = "Tasks: Run Project Command…";

pub fn command_alias(command: Command) -> Option<&'static str> {
    match command {
        Command::RunTask => Some("Tasks: Run Task…"),
        _ => None,
    }
}

/// Every command the palette can list, as its category and its name. The list is shown by
/// title, so a category's commands stand together.
pub const COMMANDS: [(&str, Command); 197] = [
    ("File: Save", Command::Save),
    ("Edit: Undo", Command::Undo),
    ("Edit: Redo", Command::Redo),
    ("Edit: Select All", Command::SelectAll),
    (
        "Edit: Add Selection to Next Find Match",
        Command::SelectNextMatch,
    ),
    ("Edit: Select All Occurrences", Command::SelectAllMatches),
    ("Edit: Add Cursor Above", Command::AddCursorAbove),
    ("Edit: Add Cursor Below", Command::AddCursorBelow),
    ("View: Close Tab", Command::CloseTab),
    ("View: Next Tab", Command::NextTab),
    ("View: Previous Tab", Command::PreviousTab),
    ("View: Open Tab 1", Command::ShowTab(1)),
    ("View: Open Tab 2", Command::ShowTab(2)),
    ("View: Open Tab 3", Command::ShowTab(3)),
    ("View: Open Tab 4", Command::ShowTab(4)),
    ("View: Open Tab 5", Command::ShowTab(5)),
    ("View: Open Tab 6", Command::ShowTab(6)),
    ("View: Open Tab 7", Command::ShowTab(7)),
    ("View: Open Tab 8", Command::ShowTab(8)),
    ("View: Open Last Tab", Command::ShowTab(9)),
    ("View: Split Pane", Command::SplitPane),
    ("View: Focus Next Pane", Command::FocusNextPane),
    ("View: Toggle Sidebar", Command::ToggleSidebar),
    ("Search: Find in Project", Command::FindInProject),
    ("Explorer: Copy File", Command::CopyFile),
    ("Explorer: Cut File", Command::CutFile),
    ("Explorer: Paste Files", Command::PasteFiles),
    ("Explorer: Save to Local", Command::SaveToLocal),
    ("Explorer: Receive Files", Command::ReceiveFiles),
    ("Git: Review Changes", Command::OpenDiff),
    ("Comments: Add Comment", Command::AddComment),
    ("Agent: Ask Agent", Command::AskAgent),
    ("Git: Blame Line", Command::BlameLine),
    ("Search: Replace in Project", Command::ReplaceInProject),
    ("Document: Toggle Markdown Source", Command::MarkdownPreview),
    ("File: Open in Browser", Command::OpenInBrowser),
    ("View: Focus Agent Pane", Command::FocusAgent),
    ("Document: Build PDF", Command::BuildPdf),
    ("Document: Export to PDF", Command::ExportPdf),
    ("Document: Export to Word", Command::ExportWord),
    ("Agent: Compare Plan Versions", Command::ComparePlanVersions),
    ("Document: Show Line in PDF", Command::ShowInPdf),
    ("View: Toggle Maximized Side Pane", Command::MaximizePane),
    ("View: Toggle Maximized Editor", Command::MaximizeEditor),
    ("Edit: Find in File", Command::FindInFile),
    ("Navigate: Go Back", Command::GoBack),
    ("Track Changes: Next Change", Command::NextChange),
    ("Track Changes: Previous Change", Command::PreviousChange),
    ("Edit: Show Hover", Command::ShowHover),
    ("Edit: Quick Fix…", Command::QuickFix),
    ("Navigate: Go Forward", Command::GoForward),
    ("Edit: Replace in File", Command::ReplaceInFile),
    ("Edit: Toggle Comment", Command::ToggleComment),
    ("View: Toggle Word Wrap", Command::ToggleWordWrap),
    (
        "View: Toggle Line Numbers on Pages",
        Command::TogglePageLineNumbers,
    ),
    ("View: Zoom In", Command::ZoomIn),
    ("View: Zoom Out", Command::ZoomOut),
    ("View: Reset Zoom", Command::ResetZoom),
    ("View: Larger Interface", Command::LargerInterface),
    ("View: Smaller Interface", Command::SmallerInterface),
    ("View: Reset Interface Size", Command::ResetInterfaceSize),
    ("View: Fold", Command::Fold),
    ("View: Unfold", Command::Unfold),
    ("View: Fold All", Command::FoldAll),
    ("View: Unfold All", Command::UnfoldAll),
    ("Edit: Duplicate Line", Command::DuplicateLine),
    ("Edit: Move Line Up", Command::MoveLineUp),
    ("Navigate: Go to Line", Command::GoToLine),
    ("Format: Bold", Command::Format(Format::Bold)),
    ("Format: Italic", Command::Format(Format::Italic)),
    ("Format: Inline Code", Command::Format(Format::Code)),
    ("Format: Heading", Command::Format(Format::Heading)),
    ("Format: Bulleted List", Command::Format(Format::Bullet)),
    ("Format: Task List", Command::Format(Format::Task)),
    ("Format: Quote", Command::Format(Format::Quote)),
    ("Comments: Send Comments to Agent", Command::SendToAgent),
    ("Comments: Copy Review as Markdown", Command::CopyReview),
    ("Comments: Save Review as Markdown…", Command::SaveReview),
    ("Comments: Next Comment", Command::NextComment),
    ("Comments: Previous Comment", Command::PreviousComment),
    ("Comments: Check My Review", Command::CheckReview),
    ("Agent: Send Selection to Agent", Command::MentionSelection),
    ("Agent: Accept Proposed Change", Command::AcceptProposal),
    ("Agent: Reject Proposed Change", Command::RejectProposal),
    ("Agent: Approve Plan", Command::ApprovePlan),
    ("Agent: Send Plan Back", Command::SendBackPlan),
    ("View: Close Side Pane", Command::CloseDock),
    ("View: Toggle Side Pane", Command::TogglePanel),
    ("Server: Restart Workspace Server", Command::RestartServer),
    ("View: Show Outline", Command::ShowOutline),
    ("View: Show Source Control", Command::ShowSourceControl),
    ("View: Show To-dos", Command::ShowTodos),
    ("To-dos: Open a To-do…", Command::OpenTodoList),
    ("View: Show Compass", Command::ShowCompass),
    ("View: Show All Projects", Command::CompassAllProjects),
    ("Compass: Track this workspace", Command::CompassTrack),
    (
        "Compass: Stop tracking this workspace",
        Command::CompassUntrack,
    ),
    ("Compass: Catch up with an agent", Command::CompassCatchUp),
    ("Compass: Ask about this project", Command::CompassAsk),
    (
        "Compass: Why is this file like this?",
        Command::CompassWhyFile,
    ),
    ("Harness: Manage project", Command::ManageProjectHarness),
    ("Harness: Set up project", Command::SetupProjectHarness),
    ("Workspace: Adopt harness", Command::AdoptProjectHarness),
    ("Agent: Show Agent Context", Command::ShowAgentContext),
    ("View: Toggle Terminal", Command::ToggleTerminal),
    ("Terminal: New Terminal", Command::NewTerminal),
    ("Comments: Show Comments", Command::ShowComments),
    ("View: Show Notifications", Command::ShowInbox),
    ("View: Show Workspaces", Command::ShowWorkspaces),
    ("View: Show Machine", Command::ShowMachine),
    ("View: Show Browser", Command::ShowBrowser),
    ("View: Show Ports", Command::ShowPorts),
    ("Agent: List Agents", Command::ListAgents),
    ("Notebook: Run Cell", Command::RunCell),
    ("Notebook: Run All Cells", Command::RunAllCells),
    ("Notebook: Clear All Outputs", Command::ClearOutputs),
    ("Notebook: Interrupt Kernel", Command::InterruptKernel),
    ("Notebook: Restart Kernel", Command::RestartKernel),
    ("Help: Getting Started", Command::ShowGuide),
    (
        "Preferences: Import VS Code Settings and Keybindings",
        Command::ImportVsCode,
    ),
    ("Help: Try a Document Review", Command::TryReview),
    ("Notes: Document Notes", Command::DocumentNotes),
    ("Comment: The Page in View", Command::CommentPage),
    ("Document: Ask About the Page in View", Command::AskPage),
    ("Comments: Go to Next Place", Command::AnchorNext),
    ("Comments: Go to Previous Place", Command::AnchorPrevious),
    ("File: New Document", Command::NewDocument),
    (
        "Track Changes: Toggle Track Changes",
        Command::ToggleTracking,
    ),
    ("Document: Toggle Spell Check", Command::ToggleSpelling),
    ("Track Changes: Accept Change", Command::AcceptChange),
    ("Track Changes: Reject Change", Command::RejectChange),
    (
        "Track Changes: Accept All Changes",
        Command::AcceptAllChanges,
    ),
    (
        "Track Changes: Reject All Changes",
        Command::RejectAllChanges,
    ),
    (
        "Agent: Review Previous Agent Turn",
        Command::ReviewPreviousTurn,
    ),
    ("Agent: Review Changes with…", Command::ReviewWith),
    ("Git: Review Before Commit or Push", Command::ReviewPass),
    ("Agent: Review Waiting Turns", Command::ReviewWaiting),
    ("Agent: Merge Agent's Work", Command::MergeAgentWork),
    (
        "Agent: Discard Agent's Worktree…",
        Command::DiscardAgentWork,
    ),
    ("Document: Review Remote Doc…", Command::ReviewRemoteDoc),
    ("Agent: Undo Agent Turn", Command::UndoTurn),
    ("Agent: Show Agent Task", Command::ShowAgentTask),
    ("Git: Commit Staged Changes", Command::Commit),
    ("Agent: Open Claude Code", Command::OpenClaude),
    ("Agent: Open Codex", Command::OpenCodex),
    (
        "Workspace: Open Folder as a Workspace",
        Command::OpenWorkspace,
    ),
    ("File: Open Recent…", Command::OpenRecent),
    ("File: Put Back Kept Edits…", Command::PutBackKeptEdits),
    (RUN_PROJECT_COMMAND, Command::RunTask),
    ("Tasks: Run Build Task", Command::RunBuildTask),
    ("Tasks: Rerun Last Task", Command::RerunLastTask),
    ("Workspace: Next Workspace", Command::NextWorkspace),
    ("Workspace: Previous Workspace", Command::PreviousWorkspace),
    ("Preferences: Open Settings", Command::OpenSettings),
    ("Git: Switch Branch", Command::SwitchBranch),
    ("Git: New Worktree…", Command::NewWorktree),
    ("Agent: Open Gemini CLI", Command::OpenGemini),
    ("Agent: Open Agent Transcript", Command::OpenTranscript),
    ("Transcript: Show All Turns", Command::ShowAllTurns),
    ("Transcript: Find in All Turns…", Command::FindAllTurns),
    ("View: Split Side Pane Right", Command::SplitSideRight),
    ("View: Split Side Pane Down", Command::SplitSideDown),
    ("Layout: Code and agent", Command::Layout(0)),
    ("Layout: Code and agents", Command::Layout(1)),
    ("Layout: Agents", Command::Layout(2)),
    ("Layout: Save Current Layout…", Command::SaveLayout),
    ("Layout: Manage Layouts…", Command::ManageLayouts),
    ("Layout: Next", Command::NextLayout),
    ("Layout: Previous", Command::PreviousLayout),
    ("View: Zoom Split", Command::ZoomSplit),
    ("Agent: Rename Pane Tab", Command::RenamePaneTab),
    ("Navigate: Go to Definition", Command::GoToDefinition),
    ("Navigate: Go to Symbol in Editor", Command::GoToSymbol),
    (
        "Navigate: Go to Symbol in Workspace",
        Command::GoToWorkspaceSymbol,
    ),
    ("Navigate: Go to References", Command::GoToReferences),
    ("Edit: Format Document", Command::FormatDocument),
    ("Edit: Complete", Command::Complete),
    ("Edit: Rename Symbol", Command::RenameSymbol),
    ("Edit: Show Context Menu", Command::ShowContextMenu),
    // Git
    ("Git: Stash Changes", Command::Stash),
    ("Git: Stash Including Untracked", Command::StashUntracked),
    ("Git: Stash Staged Changes", Command::StashStaged),
    ("Git: Pop Latest Stash", Command::PopStash),
    ("Git: Apply Stash…", Command::ApplyStash),
    ("Git: Pop Stash…", Command::PickStashToPop),
    ("Git: Drop Stash…", Command::DropStash),
    ("Git: Compare With…", Command::CompareWith),
    ("Git: Show Git History", Command::ShowHistory),
    ("Git: Show File History", Command::FileHistory),
    (
        "Merge Conflict: Accept Current Change",
        Command::AcceptCurrent,
    ),
    (
        "Merge Conflict: Accept Incoming Change",
        Command::AcceptIncoming,
    ),
    ("Merge Conflict: Accept Both Changes", Command::AcceptBoth),
    (
        "Merge Conflict: Compare Current and Incoming",
        Command::CompareConflict,
    ),
    ("Merge Conflict: Next Conflict", Command::NextConflict),
    (
        "Merge Conflict: Previous Conflict",
        Command::PreviousConflict,
    ),
    ("Git: Abort Merge", Command::AbortMerge),
    ("File: Quit", Command::Quit),
];

/// Each palette command's name on the state route (#115): given once and kept, whatever its
/// title becomes, so a window and a server of other versions agree on what it names. A new
/// command takes a new id, and an id is never given to another command.
pub const IDS: [(&str, Command); 197] = [
    ("save", Command::Save),
    ("undo", Command::Undo),
    ("redo", Command::Redo),
    ("select_all", Command::SelectAll),
    ("select_next_match", Command::SelectNextMatch),
    ("select_all_matches", Command::SelectAllMatches),
    ("add_cursor_above", Command::AddCursorAbove),
    ("add_cursor_below", Command::AddCursorBelow),
    ("close_tab", Command::CloseTab),
    ("next_tab", Command::NextTab),
    ("previous_tab", Command::PreviousTab),
    ("show_tab_1", Command::ShowTab(1)),
    ("show_tab_2", Command::ShowTab(2)),
    ("show_tab_3", Command::ShowTab(3)),
    ("show_tab_4", Command::ShowTab(4)),
    ("show_tab_5", Command::ShowTab(5)),
    ("show_tab_6", Command::ShowTab(6)),
    ("show_tab_7", Command::ShowTab(7)),
    ("show_tab_8", Command::ShowTab(8)),
    ("show_last_tab", Command::ShowTab(9)),
    ("split_pane", Command::SplitPane),
    ("focus_next_pane", Command::FocusNextPane),
    ("toggle_sidebar", Command::ToggleSidebar),
    ("find_in_project", Command::FindInProject),
    ("copy_file", Command::CopyFile),
    ("cut_file", Command::CutFile),
    ("paste_files", Command::PasteFiles),
    ("save_to_local", Command::SaveToLocal),
    ("receive_files", Command::ReceiveFiles),
    ("open_diff", Command::OpenDiff),
    ("add_comment", Command::AddComment),
    ("ask_agent", Command::AskAgent),
    ("blame_line", Command::BlameLine),
    ("replace_in_project", Command::ReplaceInProject),
    ("markdown_preview", Command::MarkdownPreview),
    ("open_in_browser", Command::OpenInBrowser),
    ("focus_agent", Command::FocusAgent),
    ("build_pdf", Command::BuildPdf),
    ("export_pdf", Command::ExportPdf),
    ("export_word", Command::ExportWord),
    ("compare_plan_versions", Command::ComparePlanVersions),
    ("show_in_pdf", Command::ShowInPdf),
    ("maximize_pane", Command::MaximizePane),
    ("maximize_editor", Command::MaximizeEditor),
    ("find_in_file", Command::FindInFile),
    ("go_back", Command::GoBack),
    ("next_change", Command::NextChange),
    ("previous_change", Command::PreviousChange),
    ("show_hover", Command::ShowHover),
    ("quick_fix", Command::QuickFix),
    ("go_forward", Command::GoForward),
    ("replace_in_file", Command::ReplaceInFile),
    ("toggle_comment", Command::ToggleComment),
    ("toggle_word_wrap", Command::ToggleWordWrap),
    ("toggle_page_line_numbers", Command::TogglePageLineNumbers),
    ("zoom_in", Command::ZoomIn),
    ("zoom_out", Command::ZoomOut),
    ("reset_zoom", Command::ResetZoom),
    ("larger_interface", Command::LargerInterface),
    ("smaller_interface", Command::SmallerInterface),
    ("reset_interface_size", Command::ResetInterfaceSize),
    ("fold", Command::Fold),
    ("unfold", Command::Unfold),
    ("fold_all", Command::FoldAll),
    ("unfold_all", Command::UnfoldAll),
    ("duplicate_line", Command::DuplicateLine),
    ("move_line_up", Command::MoveLineUp),
    ("go_to_line", Command::GoToLine),
    ("format_bold", Command::Format(Format::Bold)),
    ("format_italic", Command::Format(Format::Italic)),
    ("format_code", Command::Format(Format::Code)),
    ("format_heading", Command::Format(Format::Heading)),
    ("format_bullet", Command::Format(Format::Bullet)),
    ("format_task", Command::Format(Format::Task)),
    ("format_quote", Command::Format(Format::Quote)),
    ("send_to_agent", Command::SendToAgent),
    ("copy_review", Command::CopyReview),
    ("save_review", Command::SaveReview),
    ("next_comment", Command::NextComment),
    ("previous_comment", Command::PreviousComment),
    ("check_review", Command::CheckReview),
    ("mention_selection", Command::MentionSelection),
    ("accept_proposal", Command::AcceptProposal),
    ("reject_proposal", Command::RejectProposal),
    ("approve_plan", Command::ApprovePlan),
    ("send_back_plan", Command::SendBackPlan),
    ("close_dock", Command::CloseDock),
    ("toggle_panel", Command::TogglePanel),
    ("show_outline", Command::ShowOutline),
    ("show_source_control", Command::ShowSourceControl),
    ("show_todos", Command::ShowTodos),
    ("open_todo_list", Command::OpenTodoList),
    ("show_compass", Command::ShowCompass),
    ("compass_all_projects", Command::CompassAllProjects),
    ("compass_track", Command::CompassTrack),
    ("compass_untrack", Command::CompassUntrack),
    ("compass_catch_up", Command::CompassCatchUp),
    ("compass_ask", Command::CompassAsk),
    ("compass_why_file", Command::CompassWhyFile),
    ("manage_project_harness", Command::ManageProjectHarness),
    ("setup_project_harness", Command::SetupProjectHarness),
    ("adopt_project_harness", Command::AdoptProjectHarness),
    ("show_agent_context", Command::ShowAgentContext),
    ("toggle_terminal", Command::ToggleTerminal),
    ("new_terminal", Command::NewTerminal),
    ("show_comments", Command::ShowComments),
    ("show_inbox", Command::ShowInbox),
    ("show_workspaces", Command::ShowWorkspaces),
    ("show_machine", Command::ShowMachine),
    ("show_browser", Command::ShowBrowser),
    ("list_agents", Command::ListAgents),
    ("run_cell", Command::RunCell),
    ("run_all_cells", Command::RunAllCells),
    ("clear_outputs", Command::ClearOutputs),
    ("interrupt_kernel", Command::InterruptKernel),
    ("restart_kernel", Command::RestartKernel),
    ("restart_workspace_server", Command::RestartServer),
    ("put_back_kept_edits", Command::PutBackKeptEdits),
    ("show_guide", Command::ShowGuide),
    ("import_vs_code", Command::ImportVsCode),
    ("try_review", Command::TryReview),
    ("document_notes", Command::DocumentNotes),
    ("comment_page", Command::CommentPage),
    ("ask_page", Command::AskPage),
    ("anchor_next", Command::AnchorNext),
    ("anchor_previous", Command::AnchorPrevious),
    ("new_document", Command::NewDocument),
    ("toggle_tracking", Command::ToggleTracking),
    ("toggle_spelling", Command::ToggleSpelling),
    ("accept_change", Command::AcceptChange),
    ("reject_change", Command::RejectChange),
    ("accept_all_changes", Command::AcceptAllChanges),
    ("reject_all_changes", Command::RejectAllChanges),
    ("review_previous_turn", Command::ReviewPreviousTurn),
    ("review_with", Command::ReviewWith),
    ("review_pass", Command::ReviewPass),
    ("review_waiting", Command::ReviewWaiting),
    ("merge_agent_work", Command::MergeAgentWork),
    ("discard_agent_work", Command::DiscardAgentWork),
    ("review_remote_doc", Command::ReviewRemoteDoc),
    ("undo_turn", Command::UndoTurn),
    ("show_agent_task", Command::ShowAgentTask),
    ("commit", Command::Commit),
    ("open_claude", Command::OpenClaude),
    ("open_codex", Command::OpenCodex),
    ("open_workspace", Command::OpenWorkspace),
    ("open_recent", Command::OpenRecent),
    ("run_task", Command::RunTask),
    ("run_build_task", Command::RunBuildTask),
    ("rerun_last_task", Command::RerunLastTask),
    ("next_workspace", Command::NextWorkspace),
    ("previous_workspace", Command::PreviousWorkspace),
    ("open_settings", Command::OpenSettings),
    ("switch_branch", Command::SwitchBranch),
    ("new_worktree", Command::NewWorktree),
    ("open_gemini", Command::OpenGemini),
    ("open_transcript", Command::OpenTranscript),
    ("show_all_turns", Command::ShowAllTurns),
    ("find_all_turns", Command::FindAllTurns),
    ("split_side_right", Command::SplitSideRight),
    ("split_side_down", Command::SplitSideDown),
    ("layout_0", Command::Layout(0)),
    ("layout_1", Command::Layout(1)),
    ("layout_2", Command::Layout(2)),
    ("save_layout", Command::SaveLayout),
    ("manage_layouts", Command::ManageLayouts),
    ("next_layout", Command::NextLayout),
    ("previous_layout", Command::PreviousLayout),
    ("zoom_split", Command::ZoomSplit),
    ("rename_pane_tab", Command::RenamePaneTab),
    ("go_to_definition", Command::GoToDefinition),
    ("go_to_symbol", Command::GoToSymbol),
    ("go_to_workspace_symbol", Command::GoToWorkspaceSymbol),
    ("go_to_references", Command::GoToReferences),
    ("format_document", Command::FormatDocument),
    ("complete", Command::Complete),
    ("rename_symbol", Command::RenameSymbol),
    ("show_context_menu", Command::ShowContextMenu),
    ("stash", Command::Stash),
    ("stash_untracked", Command::StashUntracked),
    ("stash_staged", Command::StashStaged),
    ("pop_stash", Command::PopStash),
    ("apply_stash", Command::ApplyStash),
    ("pick_stash_to_pop", Command::PickStashToPop),
    ("drop_stash", Command::DropStash),
    ("compare_with", Command::CompareWith),
    ("show_history", Command::ShowHistory),
    ("file_history", Command::FileHistory),
    ("accept_current", Command::AcceptCurrent),
    ("accept_incoming", Command::AcceptIncoming),
    ("accept_both", Command::AcceptBoth),
    ("compare_conflict", Command::CompareConflict),
    ("next_conflict", Command::NextConflict),
    ("previous_conflict", Command::PreviousConflict),
    ("abort_merge", Command::AbortMerge),
    ("quit", Command::Quit),
    ("show_ports", Command::ShowPorts),
];

/// What sets how Cellix looks on this machine, whatever's open. A state window sends these to
/// the shell too, and no program starts by them.
pub fn on_machine(command: Command) -> bool {
    matches!(
        command,
        Command::LargerInterface
            | Command::SmallerInterface
            | Command::ResetInterfaceSize
            | Command::TogglePageLineNumbers
    )
}

/// What ends in words on the status row, a question or a page brought forward, which the window
/// that asked is told of: nothing else it shows would say what came of it (1.107).
pub fn says(command: Command) -> bool {
    matches!(
        command,
        Command::AbortMerge
            | Command::BlameLine
            | Command::ComparePlanVersions
            | Command::CopyReview
            | Command::DocumentNotes
            | Command::OpenTranscript
            | Command::PutBackKeptEdits
            | Command::RestartServer
            | Command::ReviewPass
            | Command::ToggleSpelling
            | Command::TryReview
    )
}

/// What works on the workspace rather than on a file: the agents and the terminal. A state
/// window sends these to the shell, and the server runs them with or without a file open.
pub fn on_workspace(command: Command) -> bool {
    matches!(
        command,
        Command::OpenClaude
            | Command::OpenCodex
            | Command::OpenGemini
            | Command::NewTerminal
            | Command::ToggleTerminal
    )
}

/// What opens Review over the workspace's changes: a state window from 1.49 sends it to the
/// shell, as it does what works on the workspace, and draws Review from its page (#134).
pub fn on_review(command: Command) -> bool {
    command == Command::OpenDiff
}

/// What opens in the window rather than in a file: Settings (1.37). A state window sends it
/// to the shell, as it does what works on the workspace.
pub fn on_window(command: Command) -> bool {
    command == Command::OpenSettings || on_setup(command)
}

/// Commands that need a window able to draw Project setup (1.50).
pub fn on_setup(command: Command) -> bool {
    matches!(
        command,
        Command::SetupProjectHarness | Command::AdoptProjectHarness | Command::ManageProjectHarness
    )
}

/// What a command acts on when a state window sends it, by its id, its title or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// What that window shows: the page it opens, or the one in front that it closes.
    Window,
    /// A file, which the window names with the revision it has of it (`Action::Command`).
    /// Close Tab is one too where no page is in front.
    File,
    /// The workspace, whatever any window shows.
    Workspace,
    /// Nothing the server does: the window does it itself, or can't yet.
    Nowhere,
    /// Something only another window may be showing: an agent's proposal, a plan, an agent's
    /// work. It isn't settled from here until an act names it and this window showed it.
    Unseen,
}

/// The one table of what a state window's commands may do. One that opens what only frames can
/// draw is refused, as nothing there would show it or close it. There's no arm for the rest, so a
/// new command doesn't build until it's said here what it acts on.
pub fn runs(command: Command) -> Runs {
    use Command::*;
    match command {
        OpenDiff | OpenSettings | CloseTab | SetupProjectHarness | AdoptProjectHarness
        | ManageProjectHarness => Runs::Window,
        Save
        | Undo
        | Redo
        | ToggleComment
        | DuplicateLine
        | ToggleWordWrap
        | MarkdownPreview
        | BuildPdf
        | ExportPdf
        | ExportWord
        | MoveLineUp
        | FormatDocument
        | AcceptChange
        | RejectChange
        | AcceptAllChanges
        | RejectAllChanges
        | BlameLine
        | ComparePlanVersions
        | DocumentNotes
        | AcceptCurrent
        | AcceptIncoming
        | AcceptBoth
        | Command::Format(_) => Runs::File,
        OpenClaude
        | OpenCodex
        | OpenGemini
        | NewTerminal
        | ToggleTerminal
        | ImportVsCode
        | ShowBrowser
        | UndoTurn
        | Quit
        | LargerInterface
        | SmallerInterface
        | ResetInterfaceSize
        | TogglePageLineNumbers
        | ToggleSpelling
        | AbortMerge
        | CopyReview
        | OpenTranscript
        | PutBackKeptEdits
        | RestartServer
        | ReviewPass
        | TryReview => Runs::Workspace,
        AcceptProposal | RejectProposal | ApprovePlan | SendBackPlan | MergeAgentWork
        | DiscardAgentWork => Runs::Unseen,
        // Each opens a page, a list or a picker only frames can draw.
        ListAgents | OpenWorkspace | Move(..) | Newline | Type(..) | Indent | Outdent
        | DeleteBackward | DeleteForward | Copy | Cut | Paste | SelectAll | SelectNextMatch
        | NextTab | PreviousTab | ShowTab(..) | SplitPane | FocusNextPane | ToggleSidebar
        | QuickOpen | GoToSymbol | GoToWorkspaceSymbol | CommandPalette | ShowContextMenu
        | FindInProject | AddComment | AskAgent | ReplaceInProject | OpenInBrowser | FocusAgent
        | ShowInPdf | MaximizePane | MaximizeEditor | Fold | Unfold | FoldAll | UnfoldAll
        | MoveLineDown | DeleteLine | InsertLineBelow | InsertLineAbove | SelectAllMatches
        | AddCursorAbove | AddCursorBelow | NextChange | PreviousChange | NextComment
        | PreviousComment | CheckReview | NextProblem | PreviousProblem | GoToLine
        | DeleteWordLeft | DeleteWordRight | DeleteToLineStart | DeleteToLineEnd | FindInFile
        | ReplaceInFile | SendToAgent | SaveReview | CopyFile | CutFile | PasteFiles
        | SaveToLocal | ReceiveFiles | MentionSelection | ShowAgents | CloseDock | TogglePanel
        | ShowOutline | ShowSourceControl | ShowAgentContext | ShowTodos | OpenTodoList
        | ShowCompass | CompassAllProjects | CompassTrack | CompassUntrack | CompassCatchUp
        | CompassAsk | CompassWhyFile | ZoomIn | ZoomOut | ResetZoom | ShowComments | ShowInbox
        | ShowWorkspaces | ShowMachine | ShowPorts | RunCell | ClearOutputs | RunAllCells
        | InterruptKernel | RestartKernel | ShowGuide | CommentPage | AskPage | AnchorNext
        | AnchorPrevious | NewDocument | ToggleTracking | ReviewPreviousTurn | ReviewWith
        | ReviewWaiting | ReviewRemoteDoc | ShowAgentTask | Commit | NextWorkspace
        | PreviousWorkspace | NewWorktree | ShowAllTurns | FindAllTurns | RenamePaneTab
        | SplitSideRight | SplitSideDown | ZoomSplit | LayoutMenu | Layout(..) | SaveLayout
        | ManageLayouts | NextLayout | PreviousLayout | SwitchBranch | OpenRecent | RunTask
        | RunBuildTask | RerunLastTask | GoToDefinition | QuickFix | ShowHover | GoBack
        | GoForward | GoToReferences | Complete | RenameSymbol | SelectLines(..) | PasteLine
        | Stash | StashUntracked | StashStaged | PopStash | ApplyStash | PickStashToPop
        | DropStash | CompareWith | ShowHistory | FileHistory | CompareConflict | NextConflict
        | PreviousConflict | Cancel => Runs::Nowhere,
    }
}

/// A palette command's id on the state route.
pub fn id_of(command: Command) -> Option<&'static str> {
    IDS.iter().find(|(_, c)| *c == command).map(|(id, _)| *id)
}

/// The palette command an id names, if this side knows it.
pub fn by_id(id: &str) -> Option<Command> {
    IDS.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command the palette lists has one id, no two share one, and an id is plain
    /// lowercase words, so a new command can't reach the state route without one.
    #[test]
    fn every_palette_command_has_its_own_stable_id() {
        for (title, command) in COMMANDS {
            let ids: Vec<_> = IDS.iter().filter(|(_, c)| *c == command).collect();
            assert_eq!(ids.len(), 1, "{title} needs one id in IDS");
            assert_eq!(by_id(ids[0].0), Some(command));
        }
        for (i, (id, _)) in IDS.iter().enumerate() {
            assert!(
                id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "{id}"
            );
            assert!(!IDS[..i].iter().any(|(other, _)| other == id), "{id} twice");
        }
        assert_eq!(by_id("no_such_command"), None);
    }

    /// Every command has its place in the table of what a state window may run: `runs` has no
    /// arm for the rest, so one left out doesn't build. What works on the workspace, opens a
    /// page or answers something unseen is there as such, and the rest of the lists agree.
    #[test]
    fn every_command_says_what_a_state_window_may_run_it_on() {
        for (title, command) in COMMANDS {
            let runs = runs(command);
            if on_workspace(command) {
                assert_eq!(runs, Runs::Workspace, "{title}");
            }
            if on_window(command) || on_review(command) {
                assert_eq!(runs, Runs::Window, "{title}");
            }
        }
        for settles in ["accept_proposal", "reject_proposal", "approve_plan"] {
            assert_eq!(by_id(settles).map(runs), Some(Runs::Unseen), "{settles}");
        }
        assert_eq!(runs(Command::DeleteBackward), Runs::Nowhere);
    }
}
