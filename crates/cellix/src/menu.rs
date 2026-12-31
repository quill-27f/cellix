//! The frame route's menus: what their rows do (`Action`). The menu itself, which a state
//! window draws too, is `cellix_components::menu`'s (#115).

use std::path::PathBuf;

use cellix_doc::table::Edit as TableEdit;
use cellix_input::Command;

use crate::palette::keys_of;
use crate::toolbar::Tool;

pub use cellix_components::menu::{Choice, PADDING};

/// A row of a frame window's menu.
pub type Item = cellix_components::menu::Item<Action>;
/// A frame window's menu.
pub type Menu = cellix_components::menu::Menu<Action>;
/// What a press or a key did in a frame window's menu.
pub type Outcome = cellix_components::menu::Outcome<Action>;

/// What a row of a menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Run(Command),
    /// Lists the Comments pane in another order.
    SortComments(crate::threads::Sort),
    /// Sets the file in front at this zoom, in percent, from the bar's zoom.
    Zoom(u16),
    /// One of a comment card's buttons, from its "⋯" where it has no room on the card: Edit
    /// and Delete, and on a short card what doesn't fit its row.
    Card(crate::threads::Hit),
    /// A reply's: its comment, and the reply the menu was opened on.
    EditReply(u32, crate::threads::ReplyOf),
    DeleteReply(u32, crate::threads::ReplyOf),
    /// One of the language server's fixes, by its place in the list it sent: done only while
    /// the file it was asked about is as it was then.
    ServerFix(usize),
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    /// What's selected in the Explorer, one row or many, after one question.
    Delete(Vec<PathBuf>),
    CopyPath(PathBuf),
    CopyRelativePath(PathBuf),
    /// The paths of the rows selected in the Explorer, one a line, whole or from the project.
    CopyPaths {
        paths: Vec<PathBuf>,
        relative: bool,
    },
    /// The Explorer's own clipboard: the files selected, copied or cut, for a folder to
    /// paste into.
    CopyFile {
        paths: Vec<PathBuf>,
        cut: bool,
    },
    PasteFiles(PathBuf),
    Reveal(PathBuf),
    /// A file to reveal, open with its app or download, on the window's own computer (#106).
    OfferFile(cellix_wire::files::Open, PathBuf),
    /// Opens a link's address as a click on it does: in the side pane's browser where there
    /// is one, the system's otherwise.
    OpenLink(String),
    /// Puts a link's address on the clipboard: what it goes to, not the words it's shown as.
    CopyLink(String),
    /// Opens a file a link names, at a line counting from one where it names one.
    OpenFile(PathBuf, Option<usize>),
    /// Goes to a comment a mention of it names.
    ShowComment(u32),
    /// Puts words on the clipboard, as every copy goes, and says what they were.
    CopyWords(String, &'static str),
    CloseTab(TabOf),
    CloseOtherTabs(TabOf),
    CloseAllTabs,
    Tool(Tool),
    Table(TableEdit),
    /// Merges, splits or colours the cells a selection takes.
    Cells(cellix_doc::cells::CellEdit),
    /// Sizes the image at the caret, in percent of the page.
    ImageWidth(u32),
    ReplaceImage,
    RemoveImage,
    ChooseImage,
    PasteImage,
    TypeImagePath,
    /// Adds a picture to the comment being written: one of the project's, or the
    /// clipboard's.
    AttachPicture,
    AttachClipboard,
    /// Adds a new diagram from a template.
    Diagram(usize),
    /// Adds a drawing to a paper from a template.
    PaperDiagram(usize),
    /// Puts a suggested word in place of a range of a document, as the document was when the
    /// menu opened: its editor and revision, so an edit since does nothing rather than land
    /// the word somewhere else.
    Fix {
        editor: u64,
        revision: u64,
        start: usize,
        end: usize,
        text: String,
    },
    /// Stops counting a word as wrong.
    Learn(String),
    /// Undoes one line of a change in Review.
    RejectLine(cellix_review::LineUndo),
    AddCodeCell,
    /// Something on the Task page.
    Task(crate::app::TaskAct),
    /// Runs a program in the side pane, to set something up.
    InPane(String, Vec<String>),
    /// Opens the rows under this one, beside it.
    Submenu,
    /// Brings a file's tab to the front, from the list of those out of view.
    ShowTab(usize),
    /// Opens the to-do with this id in its dialog, whatever the list holds by now.
    OpenTodo(String),
    /// Opens the comment a to-do was made from, at its words.
    OpenDiscussion(String, u32),
    /// Opens a document's Notes entry in a tab: one per document, kept outside it.
    DocumentNotes(PathBuf),
    /// Removes the to-do with this id, whatever the list holds by now.
    RemoveTodo(String),
    /// Gives a to-do, or a recommendation that becomes one, to an agent: Give's ▾.
    Give(crate::give::Giving, crate::give::GiveTo),
    /// Makes the agent in the side pane's tab with this serial the harness's role with this
    /// file name: Link an agent…'s menu on Manage harness (#198).
    LinkRole(String, u64),
    /// Says who answers for the to-do in the dialog under the menu: you, or an agent's tab.
    TodoOwner(String),
    /// Opens the transcript of the agent in a tab of the side pane.
    Transcript(SessionOf),
    /// Closes a tab of the side pane.
    CloseSession(SessionOf),
    /// Asks for a name for a tab of the side pane.
    RenameSession(SessionOf),
    /// Opens an agent where it can be read and typed to, as a press on its row does.
    OpenAgent(SessionOf),
    /// Gives an agent a tab of its own and brings it to the front.
    OpenAgentInTab(SessionOf),
    /// Takes an agent's tab away while it runs on: its row in Agents brings it back.
    SendToBackground(SessionOf),
    /// Asks before stopping an agent.
    StopSession(SessionOf),
    /// Shows agents under another in the lists, and only shows them there: the person's Put
    /// Under, for one agent or for every one the same ended agent started (to-do #250). It
    /// gives the other no right over them. They're those the menu named as it opened: where
    /// they've changed since, nothing is moved.
    PutUnder {
        of: Vec<SessionOf>,
        lead: SessionOf,
    },
    /// Takes agents out from under the one the person put them under, by the key it was kept
    /// by: one, or every one put under it, as the menu named them.
    TakeOutFromUnder {
        of: Vec<SessionOf>,
        from: String,
    },
    PlaceSession(SessionOf, usize, Option<bool>),
    /// Brings a tab of the side pane to the front, from the list of every tab.
    PaneTab(crate::dock::PaneTab),
    /// Lists what can be started in the side pane, as its + does.
    PaneNew,
    /// Starts a program in the side pane: an agent, or a terminal (`agents::SHELL.1`).
    Start(String),
    /// Starts an agent with a role's prompt as its first: the role's file name without
    /// `.md`, the program and the prompt.
    StartRole(String, &'static str, String),
    /// Writes a new role from a template where it's kept, and opens it.
    NewRole(crate::roles::Source),
    /// Opens a role's file to edit.
    EditRole(PathBuf),
    /// Copies a role to where `to` keeps them: from its file, or a built-in's text by its
    /// file's name. With `edit`, the copy opens: the binary's own is never edited.
    CopyRole {
        file: Option<PathBuf>,
        stem: String,
        to: crate::roles::Source,
        edit: bool,
    },
    /// Starts a role, by its place in the Agents tab's list.
    StartListedRole(usize),
    /// Asks to delete a role's file.
    DeleteRole(PathBuf),
    /// Starts this agent reviewing the changes.
    ReviewWith(String),
    /// Opens Settings at Integrations, where agents are set up.
    SetUpAgents,
    /// Reviews what changed in a worktree, as a click on its row does.
    ReviewWorktree(PathBuf),
    /// Asks to take a worktree away.
    RemoveWorktree(PathBuf),
    /// Reads remote docs through this MCP server, from now on.
    RemoteServer(String),
    /// Lists the MCP servers to read remote docs through.
    PickRemoteServer,
    /// Asks to take a remote doc and its comments off this machine, by its folder's name.
    EndReview(String),
    /// Approves the waiting plan to be carried out on this machine of the person's, by name.
    RunOn(String),
    /// Moves the agent in a tab of the side pane to another machine, with its conversation.
    MoveTo(SessionOf, String),
    /// Brings the agent a tab shows from another machine to this one, with its conversation.
    MoveHere(SessionOf),
    /// Reads what the agent a tab shows from another machine has changed there.
    ReviewAway(SessionOf),
}

/// A tab of the editor by what it holds, not its place: another window's close moves the
/// tabs after it while a tab's menu is open here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabOf {
    /// The Task page's tab, which follows the files'.
    Task,
    /// A file's, by its editor's identity (`Editor::object`).
    Editor(u64),
}

/// A tab of the side pane by its session's own number (`Session::local_id`), not its place:
/// a tab before it that ends or is closed elsewhere moves it while a menu or prompt is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionOf(pub usize);

impl Choice for Action {
    fn submenu() -> Self {
        Action::Submenu
    }

    fn is_submenu(&self) -> bool {
        matches!(self, Action::Submenu)
    }

    fn keys(&self) -> Option<&'static str> {
        match self {
            Action::Run(command) => keys_of(*command),
            _ => None,
        }
    }

    // Leave a margin past the count and author on the comment underneath. A console has no
    // shadow to separate the two.
    fn cells_wide(&self) -> Option<u16> {
        matches!(self, Action::SortComments(_)).then_some(28)
    }
}

impl From<cellix_components::page_menu::Pick> for Action {
    fn from(pick: cellix_components::page_menu::Pick) -> Self {
        use cellix_components::page_menu::Pick;
        match pick {
            Pick::Run(cmd) => Self::Run(cmd),
            Pick::ImageWidth(width) => Self::ImageWidth(width),
            Pick::ReplaceImage => Self::ReplaceImage,
            Pick::RemoveImage => Self::RemoveImage,
            Pick::AddCodeCell => Self::AddCodeCell,
            Pick::Table(edit) => Self::Table(edit),
            Pick::Cells(edit) => Self::Cells(edit),
            Pick::Tool(tool) => Self::Tool(tool),
        }
    }
}

impl From<Command> for Action {
    fn from(command: Command) -> Self {
        Action::Run(command)
    }
}

/// Filter submenus as well as root commands. A system browser on a
/// text-only client is still useful for a URL or rendered document.
pub fn for_client(mut items: Vec<Item>, client: cellix_components::support::Client) -> Vec<Item> {
    use cellix_components::support::Support;
    items.retain_mut(|item| {
        if !item.sub.is_empty() {
            item.sub = for_client(std::mem::take(&mut item.sub), client);
            if item.sub.is_empty() {
                return false;
            }
        }
        if let Some(Action::Run(command)) = item.action.as_ref() {
            match client.command(*command) {
                Support::Unavailable(_) | Support::WorkspaceSwitcher => return false,
                Support::SystemBrowser => item.label = "Open in System Browser".into(),
                _ => {}
            }
        }
        true
    });
    if let Some(first) = items.first_mut() {
        first.rule = false;
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_menus_offer_only_commands_the_client_can_use() {
        use cellix_components::support::Client;
        let items = || {
            vec![
                Item::submenu(
                    "View",
                    vec![
                        Item::run("Browser", Command::ShowBrowser),
                        Item::run("Open in Browser", Command::OpenInBrowser).after_rule(),
                    ],
                ),
                Item::submenu("Size", vec![Item::run("Larger", Command::LargerInterface)]),
                Item::run("Workspaces", Command::ShowWorkspaces),
            ]
        };
        let cells = for_client(items(), Client::Cell);
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].sub.len(), 1);
        assert_eq!(cells[0].sub[0].label, "Open in System Browser");
        assert!(!cells[0].sub[0].rule);
        assert_eq!(cells[1].label, "Workspaces");
        let pixel = for_client(items(), Client::Pixel);
        assert_eq!(pixel.len(), 3);
        assert_eq!(pixel[0].sub.len(), 2);
        let desktop = for_client(items(), Client::Desktop { browser: true });
        assert_eq!(desktop.len(), 2);
        assert_eq!(desktop[0].sub.len(), 2);
        let external = for_client(items(), Client::Desktop { browser: false });
        assert_eq!(external[0].sub[0].label, "Open in System Browser");
    }
}
