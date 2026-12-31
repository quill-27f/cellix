//! The page of a window with nothing open, from the facts the workspace sends (1.107), laid
//! out and drawn as on frames (`crate::start_page`).

use cellix_input::Command;
use cellix_render::{Grid, Rect};
use cellix_wire::start_page::{Press, SINCE};
use cellix_wire::state::{Action, SHELL};

use super::{Hit, Layout, Out, Replica, Window};
use crate::look::Look;
use crate::start_page::{Do, StartPage};

/// What it sends by a press of its own, from the page or from the palette.
pub(super) fn command(command: Command) -> bool {
    matches!(
        command,
        Command::NewDocument | Command::ShowGuide | Command::ImportVsCode
    )
}

impl Window {
    /// Draws the page where the files would be, with no file open and no page over them.
    pub(super) fn draw_start(
        &mut self,
        replica: &Replica,
        layout: &Layout,
        look: Look,
        grid: &mut Grid,
    ) {
        let Some(page) = replica.shell.start.as_deref() else {
            return;
        };
        let (left, bottom) = (layout.tabs.x, layout.panes.first().map_or(0, Rect::bottom));
        // A drawer stands over it.
        let covered = layout.tree.is_some_and(|tree| tree.right() > left);
        if !replica.shell.tabs.is_empty() || layout.tabs.w == 0 || covered {
            return;
        }
        let start = StartPage {
            page,
            main: Rect::new(left, 0, layout.tabs.w, bottom),
            beside: self.side.active.is_some(),
            compact: self.compact(),
            // Desktop has the workspaces in a list of its own.
            elsewhere: if self.foot.framed {
                |_| false
            } else {
                crate::start_page::in_switcher
            },
        };
        let hint = |command, keys: &str| self.bindings.hint(command, keys, false);
        start.draw(look, self.hover, hint, grid);
        let places = start.places().into_iter();
        self.hits
            .extend(places.map(|(at, what)| (at, Hit::Start(what))));
    }

    pub(super) fn press_start(&mut self, replica: &mut Replica, what: Do) -> Vec<Out> {
        let page = replica.shell.start.as_deref();
        let press = match what {
            // It opens the side pane, with what can be started in it.
            Do::Run(Command::ShowAgents) => return self.toggle_agents(replica),
            Do::Run(command) => return self.key_command(replica, command).unwrap_or_default(),
            Do::Agent(at) => page
                .and_then(|page| page.agents.get(at))
                .map(|(name, _)| Press::Agent(at as u16, name.clone())),
            Do::Recent(at) => page
                .and_then(|page| page.recent.get(at))
                .map(|entry| Press::Recent(at as u16, entry.clone())),
        };
        let Some(press) = press else {
            return Vec::new();
        };
        let starts = matches!(press, Press::Agent(..));
        let out = self.act_on(replica, SHELL, Action::StartPage(press));
        if starts {
            self.launching = Some(super::launch::Launch::new(self.serial));
        }
        out
    }

    /// New Document, the guide and VS Code's settings, None for any other command.
    pub(super) fn start_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        if !self::command(command) {
            return None;
        }
        if replica.minor < SINCE {
            self.said = Some("Update the server to do this here".into());
            return Some(Vec::new());
        }
        let press = match command {
            Command::NewDocument => {
                self.prompt = Some((super::go_to_line::Prompt::Document, Default::default()));
                return Some(Vec::new());
            }
            Command::ShowGuide => Press::Guide,
            _ => Press::ImportVsCode,
        };
        Some(self.act_on(replica, SHELL, Action::StartPage(press)))
    }

    /// What the foot says with nothing open. Desktop has a way to quit of its own.
    pub(super) fn start_hints(&self) -> String {
        let count = match (self.compact(), self.foot.framed) {
            (true, _) => 1,
            (_, false) => 2,
            _ => 3,
        };
        let hints = [
            (Command::QuickOpen, "Ctrl+P", "open"),
            (Command::OpenDiff, "Ctrl+G", "review"),
            (Command::Quit, "Ctrl+Q", "quit"),
        ];
        (hints.into_iter().take(count))
            .filter_map(|(command, key, verb)| {
                let key = self.bindings.hint(command, key, false)?;
                Some(format!("{key} {verb}"))
            })
            .collect::<Vec<_>>()
            .join("  ")
    }

    /// The name New Document was given.
    pub(super) fn new_document(&mut self, replica: &Replica, name: String) -> Vec<Out> {
        if name.is_empty() {
            return Vec::new();
        }
        let press = Press::NewDocument(name);
        self.act_on(replica, SHELL, Action::StartPage(press))
    }
}
