//! The menu a secondary press opens on what a program's output names, as on frames: Open Link
//! and Copy Link on a web address, Open File and Copy Path on a file's name. It is the frame
//! route's own menu (`crate::menu`), drawn over the window and taking its keys and presses
//! while it's open.

use cellix_input::{Key, KeyEvent};
use cellix_render::{Measure, Rect};
use cellix_wire::state::{Action, SHELL};
use cellix_wire::{Input, MouseKind};

use super::{Named, Out, Window};
use crate::menu::{Choice, Item, Menu, Outcome};
use crate::state::replica::Replica;

/// What a code file's menu was opened on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeAt {
    pub id: u64,
    pub revision: u64,
    pub range: (u64, u64),
}

/// What a row of a link's menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkPick {
    Explorer(super::tree_menu::Pick),
    Tab(super::tab_menu::Pick),
    PageLink(super::page::menu::Follow, bool),
    Task(super::task::Pick),
    Page(super::page::menu::Target),
    Source(u64, cellix_input::Command),
    EndReview(cellix_wire::remote::Doc, u64),
    Remote(cellix_wire::remote::Press),
    ProjectPicture,
    ClipboardPicture,
    CommentOrder(crate::threads::Sort),
    TodoOwner(Option<u64>, String),
    TodoTool(crate::toolbar::Tool),
    TodoDiagram(usize),
    /// A tool of a page's bar, and the column its own menu or picker is under.
    PageTool(crate::toolbar::Tool, u16),
    PageDiagram(usize),
    PagePicture,
    PageClipboard,
    PagePicturePath,
    /// Exports the file in front, on the server.
    Export(cellix_input::Command),
    TodoPicture,
    TodoPicturePath,
    OpenTodo(String, u64),
    GiveTodo {
        row: Option<(String, u64)>,
        recipient: Box<cellix_wire::compass::Giver>,
    },
    RemoveTodo(String, u64),
    Discussion(cellix_wire::review::todos::CommentLink),
    CardCopy(u64, String, &'static str),
    CardLink(u64, u32, String),
    Deliver(
        u64,
        u32,
        cellix_wire::comments::SendWhat,
        cellix_wire::comments::Destination,
    ),
    Comment(u32, u64, crate::threads::Hit),
    StartProgram {
        serial: u64,
        index: u32,
        launch: bool,
    },
    /// A program whose tab its group's strip has no room for.
    ShowProgram(cellix_wire::state::ObjectId),
    /// A view whose tab the side pane's strip has no room for.
    ShowPanel(super::side::Panel),
    /// Sets the file in front at this size, in percent.
    Zoom(u16),
    /// Fix `index` of those offered for the ask with this serial, on this document.
    Fix {
        id: u64,
        serial: u64,
        index: u32,
    },
    /// A command of a code file's own menu, on what was selected as it opened.
    Code(cellix_input::Command, CodeAt),
    /// Runs one of the window's own commands.
    Run(cellix_input::Command),
    NewWorktree,
    /// A row of a menu the workspace made (`agents`).
    Offered {
        serial: u64,
        path: Vec<u16>,
    },
    Reviewer(cellix_wire::state::ReviewWith),
    Machine {
        serial: u64,
        index: u32,
    },
    Setup {
        revision: u64,
        row: usize,
    },
    /// Opens it, as a Ctrl+press on it does.
    Open(Named),
    /// Puts these words on the clipboard, saying so.
    Copy(String, &'static str),
    /// A link's menu has none; what a submenu's row would hold.
    Submenu,
    /// Gives a recommendation of the project at `root`, by its id, to one Give's ▾ offered
    /// (1.40).
    Give {
        revision: u64,
        root: std::path::PathBuf,
        preview: bool,
        id: String,
        to: cellix_wire::compass::GiveTo,
    },
}

impl Choice for LinkPick {
    fn keys(&self) -> Option<&'static str> {
        match self {
            Self::Page(target) => target.keys(),
            Self::Code(command, _) => crate::commands::keys_of(*command),
            Self::Zoom(crate::zoom::NORMAL) => Some("Ctrl+0"),
            _ => None,
        }
    }

    fn submenu() -> Self {
        LinkPick::Submenu
    }

    fn is_submenu(&self) -> bool {
        matches!(self, LinkPick::Submenu)
    }
}

/// A link's menu: its two rows, as the frame route's `link_items`.
fn items(named: Named) -> Vec<Item<LinkPick>> {
    let (open, copy, words, copied) = match &named {
        Named::Web(address) => ("Open Link", "Copy Link", address.clone(), "Copied the link"),
        Named::File(file, _) => ("Open File", "Copy Path", file.clone(), "Copied the path"),
    };
    vec![
        Item::new(open, LinkPick::Open(named)),
        Item::new(copy, LinkPick::Copy(words, copied)),
    ]
}

impl Window {
    /// A secondary press at `(x, y)` on the side pane's program: on what its output names, a
    /// web address or what looks like a file, its menu opens under the pointer, as on frames.
    /// Whether a file is there is the server's to say, when it's opened. False elsewhere.
    pub(super) fn open_link_menu(
        &mut self,
        replica: &Replica,
        (x, y): (f32, f32),
        measure: &dyn Measure,
    ) -> bool {
        let Some(named) = self.named_at(replica, x, y).filter(Named::looks_openable) else {
            return false;
        };
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let at = (x.max(0.0) as u16, y.max(0.0) as u16 + 1);
        self.menu = Some(Menu::new(at, items(named), measure, screen));
        true
    }

    /// Input while a link's menu is open: it takes every key and press, as a frame window's
    /// does. A press on a row, or Enter on the one picked, does what it says; Esc, or a press
    /// outside, closes it. Another secondary press closes it and is taken afresh.
    pub(super) fn menu_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let menu = self.menu.as_mut()?;
        // Holding Enter to choose the palette command must not also start an agent.
        if matches!(input, Input::Key { repeat: true, .. })
            && (matches!(
                menu.first_action(),
                Some(
                    LinkPick::Reviewer(_)
                        | LinkPick::StartProgram { .. }
                        | LinkPick::Offered { .. }
                        | LinkPick::GiveTodo { .. }
                )
            ))
        {
            return Some(Vec::new());
        }
        let outcome = match input {
            Input::Mouse {
                kind: MouseKind::Move,
                x,
                y,
                ..
            } => {
                // A menu takes the pointer: nothing under it is lit by it, as on frames.
                menu.hover(x.max(0.0) as u16, *y);
                self.hover = None;
                return Some(Vec::new());
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => menu.click(x.max(0.0) as u16, *y),
            Input::Mouse {
                kind: MouseKind::Right,
                ..
            } => {
                self.menu = None;
                return None;
            }
            Input::Mouse { .. } => return Some(Vec::new()),
            Input::Key { key, mods, .. } => {
                let KeyEvent { key, .. } = cellix_wire::key_event(*key, *mods);
                menu.key(key)
            }
            // A row's own key picks it, as a typed letter.
            Input::Text(text) => match text.chars().collect::<Vec<_>>()[..] {
                [c] if !c.is_control() => menu.key(Key::Char(c)),
                _ => Outcome::Stay,
            },
        };
        Some(match outcome {
            Outcome::Chose(pick) => {
                self.menu = None;
                self.pick_from_menu(replica, pick, measure)
            }
            Outcome::Stay => Vec::new(),
            Outcome::Outside => {
                self.menu = None;
                Vec::new()
            }
        })
    }

    /// What a right click on code offers, as on frames. Inside the selection it keeps it;
    /// elsewhere the caret goes under the pointer, in that pane.
    pub(super) fn code_menu(
        &mut self,
        replica: &Replica,
        (x, y): (f32, f32),
        measure: &dyn Measure,
    ) -> bool {
        if replica.minor < cellix_wire::comments::ADD_SINCE
            || self.over().is_some()
            || self.pending() > 0
        {
            return false;
        }
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        let Some(super::Hit::Text { pane, line, column }) = self.hit(at.0, at.1) else {
            return false;
        };
        let Some(id) = self.panes[pane].doc else {
            return false;
        };
        let Some(doc) = replica.doc(id).filter(|d| d.known) else {
            return false;
        };
        if !replica
            .shell
            .tabs
            .iter()
            .any(|t| t.id == id && !t.path.is_empty())
        {
            return false;
        }
        self.focus = pane;
        self.side.focused = false;
        self.clear_carets();
        let place = (line, column);
        if !self.panes[pane]
            .selection()
            .is_some_and(|(a, b)| a <= place && place < b)
        {
            self.panes[pane].place(place, false);
        }
        let Some(range) = self.panes[pane].range(doc) else {
            return false;
        };
        let at_code = CodeAt {
            id,
            revision: doc.head.revision,
            range,
        };
        let items = self.code_items(replica, at_code);
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, items, measure, screen);
        if menu.top() == 1 {
            menu.hang(measure, screen);
        }
        self.menu = Some(menu);
        true
    }

    /// The rows of a code file's menu: what its language server can do, greyed without one to
    /// ask, then what the frame route's `editor_items` has for code.
    fn code_items(&self, replica: &Replica, at: CodeAt) -> Vec<Item<LinkPick>> {
        use cellix_input::Command;
        let run = |label, command| Item::new(label, LinkPick::Code(command, at));
        if replica.minor < cellix_wire::state::LANGUAGE_SINCE {
            return vec![run("Add Comment", Command::AddComment)];
        }
        let tab = replica.shell.tabs.iter().find(|t| t.id == at.id);
        let facts = tab.and_then(|t| t.facts.as_ref());
        let served = facts.is_some_and(|f| f.served);
        let formats = facts.is_some_and(|f| f.formats);
        let paged = tab.is_some_and(|t| cellix_core::opens_as_page(std::path::Path::new(&t.path)));
        let selected = at.range.0 != at.range.1;
        let mut items = Vec::new();
        if paged {
            items.push(run("Show Page", Command::MarkdownPreview));
        }
        items.extend([
            run("Go to Definition", Command::GoToDefinition).when(served),
            run("Go to References", Command::GoToReferences).when(served),
            run("Rename Symbol", Command::RenameSymbol).when(served),
            run("Quick Fix…", Command::QuickFix).when(served),
            run("Format Document", Command::FormatDocument).when(formats),
            run("Cut", Command::Cut).after_rule().when(selected),
            run("Copy", Command::Copy).when(selected),
            run("Paste", Command::Paste),
            run("Toggle Comment", Command::ToggleComment).after_rule(),
            run("Add Comment", Command::AddComment),
            run("Send Selection to Agent", Command::MentionSelection).when(selected),
            run("Command Palette…", Command::CommandPalette).after_rule(),
        ]);
        items
    }

    /// Does a row of a code file's menu, while the file and what's selected in it are as they
    /// were when the menu opened.
    fn pick_code(
        &mut self,
        replica: &mut Replica,
        command: cellix_input::Command,
        at: CodeAt,
    ) -> Vec<Out> {
        use cellix_input::Command;
        let same = self.file() == Some(at.id)
            && replica.doc(at.id).is_some_and(|d| {
                d.head.revision == at.revision && self.panes[self.focus].range(d) == Some(at.range)
            });
        if !same {
            self.said = Some("The selection changed. Open the menu again".into());
            return Vec::new();
        }
        match command {
            Command::AddComment => self.add_comment(replica),
            Command::Paste => self.paste_held(replica),
            Command::MentionSelection => self.mention_selection(replica, at.id),
            _ => self.key_command(replica, command).unwrap_or_default(),
        }
    }

    /// Pastes this computer's clipboard, or what the window last copied where it can't be read.
    pub(super) fn paste_held(&mut self, replica: &Replica) -> Vec<Out> {
        let held = self.page.documents.and_then(|client| client.clipboard());
        let text = held.unwrap_or_else(|| self.vim.register.clone());
        if text.is_empty() {
            return Vec::new();
        }
        self.type_text(replica, &text, false)
    }

    /// Mentions the lines selected in the pane in use to the agent beside it.
    pub(super) fn mention_selection(&mut self, replica: &Replica, id: u64) -> Vec<Out> {
        if replica.minor < cellix_wire::state::WRAP_SINCE {
            self.said = Some("Update Cellix to send this selection".into());
        } else if self.pending() != 0 {
            self.said = Some("Wait for this edit before sending the selection".into());
        } else if let Some((from, to)) =
            (replica.doc(id)).and_then(|d| self.panes[self.focus].range(d))
        {
            return self.act(replica, Action::Mention { from, to });
        }
        Vec::new()
    }

    fn pick_from_menu(
        &mut self,
        replica: &mut Replica,
        pick: LinkPick,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        match pick {
            LinkPick::Page(target) if self.page.menu_seen => {
                self.pick_page(replica, target, measure, false)
            }
            LinkPick::Page(_) => Vec::new(),
            LinkPick::PageLink(link, copy) if self.page.menu_seen => {
                self.follow_page_link(replica, link, copy)
            }
            LinkPick::PageLink(..) => Vec::new(),
            LinkPick::Source(rev, cmd) => self.source_menu_pick(rev, cmd),
            LinkPick::StartProgram {
                serial,
                index,
                launch,
            } => self.pick_starter(replica, serial, index, launch),
            LinkPick::NewWorktree => self.new_worktree(replica),
            LinkPick::Explorer(pick) => self.pick_explorer(replica, pick),
            LinkPick::Tab(pick) => self.pick_tab(replica, pick),
            LinkPick::Zoom(size) => {
                self.zoom_to(replica, size);
                Vec::new()
            }
            LinkPick::Offered { serial, path } => {
                self.act_on(replica, SHELL, Action::PickMenu { serial, path })
            }
            LinkPick::Reviewer(press) => self.pick_reviewer(replica, press),
            LinkPick::Remote(press) => self.remote_press(replica, press),
            LinkPick::EndReview(document, revision) => {
                self.end_remote_review(replica, document, revision)
            }
            LinkPick::GiveTodo { row, recipient } => {
                self.give_task(replica, row, *recipient, false)
            }
            LinkPick::OpenTodo(id, version) => self.begin_todo(
                replica,
                cellix_wire::review::todos::Target::Existing { id, version },
            ),
            LinkPick::RemoveTodo(id, version) => self.act_on(
                replica,
                cellix_wire::state::SHELL,
                cellix_wire::state::Action::EditTodo(cellix_wire::review::todos::Edit::RemoveRow {
                    id,
                    version,
                }),
            ),
            LinkPick::Discussion(link) => self.open_discussion(replica, &link),
            LinkPick::TodoOwner(serial, label) => {
                if let Some(todo) = self.comments.todo.as_mut() {
                    todo.owner = serial;
                    todo.form.owner = label;
                }
                Vec::new()
            }
            LinkPick::TodoPicture => {
                if self.comments.todo.is_some() {
                    self.browse_project_pictures(0)
                } else {
                    Vec::new()
                }
            }
            LinkPick::TodoPicturePath => {
                self.todo_picture_path();
                Vec::new()
            }
            LinkPick::TodoDiagram(index) => {
                self.todo_diagram(index, measure);
                Vec::new()
            }
            LinkPick::PageTool(tool, x) => self.page_tool(replica, tool, x, measure),
            LinkPick::PageClipboard => self.request_page_clipboard(replica),
            LinkPick::PagePicture => {
                let out = self.browse_project_pictures(0);
                self.picture_for = self.page_in_use(replica);
                out
            }
            LinkPick::Fix { id, serial, index } => {
                self.act_on(replica, id, Action::ApplyFix { serial, index })
            }
            LinkPick::Code(command, at) => self.pick_code(replica, command, at),
            LinkPick::Run(command) => (self.pane_command(replica, command))
                .or_else(|| self.command(replica, command, measure))
                .unwrap_or_default(),
            LinkPick::ShowPanel(panel) => {
                self.show_panel(panel);
                Vec::new()
            }
            LinkPick::ShowProgram(id) => {
                self.show_program(replica, id);
                Vec::new()
            }
            LinkPick::PagePicturePath => {
                self.prompt = Some((super::go_to_line::Prompt::Image, Default::default()));
                Vec::new()
            }
            LinkPick::Export(command) => match crate::commands::id_of(command) {
                Some(id) => self.act(replica, cellix_wire::state::Action::Command(id.into())),
                None => Vec::new(),
            },
            LinkPick::PageDiagram(index) => {
                self.page_insert(replica, crate::document::Insert::Diagram(index))
            }
            LinkPick::TodoTool(tool) => {
                self.todo_tool(tool, measure);
                Vec::new()
            }
            LinkPick::CardCopy(revision, ..) | LinkPick::CardLink(revision, ..)
                if replica
                    .comments
                    .as_ref()
                    .is_none_or(|shown| shown.revision != revision) =>
            {
                self.said = Some("The comments changed. Open the menu again".into());
                Vec::new()
            }
            LinkPick::CardLink(_, id, address) => {
                replica.comments.as_ref().map_or_else(Vec::new, |shown| {
                    self.open_card_link(replica, shown, id, address)
                })
            }
            LinkPick::Comment(id, revision, hit) => self.pick_comment(replica, id, revision, hit),
            LinkPick::Deliver(revision, thread, what, to) => {
                self.send_comment_to(replica, revision, thread, what, to)
            }
            LinkPick::ProjectPicture => self.browse_comment_pictures(replica),
            LinkPick::ClipboardPicture => self.request_comment_clipboard(replica),
            LinkPick::CommentOrder(order) => {
                self.order_comments(order);
                Vec::new()
            }
            LinkPick::Machine { serial, index } => self.choose_machine(replica, serial, index),
            LinkPick::Task(pick) => self.pick_task(replica, pick),
            LinkPick::Setup { revision, row } => self.choose_setup(replica, revision, row),
            LinkPick::Open(named) => self.open_from(replica, named),
            LinkPick::CardCopy(_, words, copied) | LinkPick::Copy(words, copied) => {
                self.said = Some(copied.into());
                vec![Out::Clipboard(words)]
            }
            LinkPick::Submenu => Vec::new(),
            LinkPick::Give {
                revision,
                root,
                preview,
                id,
                to,
            } => {
                if revision != self.compass.revision {
                    self.said = Some("Compass changed. Choose an agent again".into());
                    return Vec::new();
                }
                use cellix_wire::compass::{BriefPress, Press};
                let press = Press::Brief {
                    root,
                    preview,
                    press: BriefPress::GiveTo(id, to),
                };
                vec![super::compass::act(self, press)]
            }
        }
    }
}
