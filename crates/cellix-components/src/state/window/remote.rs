//! Reading and syncing a remote document in one state window.
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::remote::{Doc, Press, Stage};
use cellix_wire::state::{Action, SHELL};
use cellix_wire::{Input, MouseKind};

use super::{Out, Window, link_menu::LinkPick, side::Panel};
use crate::measures::{PATH_TEXT, path_words};
use crate::menu::{Item, Menu};
use crate::remote::{self, OPEN_IN_BROWSER, SYNC};
use crate::state::replica::Replica;

#[derive(Default, Debug)]
pub(super) struct Part {
    tabs: Vec<Doc>,
    pending: Option<u64>,
    sync: Option<u64>,
    pick: Option<(u64, Vec<String>)>,
}

impl Part {
    pub(super) fn wraps(&self, id: u64) -> bool {
        self.tabs.iter().any(|t| t.id == id)
    }

    pub(super) fn refused(&mut self, serial: u64) {
        if self.pending == Some(serial) {
            self.pending = None;
            self.sync = None;
        }
    }
}

/// The fewest rows a window has for the file's path to have one, as on frames.
const PATH_ROWS: u16 = 16;

impl Window {
    pub(super) fn ask_remote(&mut self, replica: &Replica) {
        if replica.minor < cellix_wire::remote::SINCE {
            self.said = Some("Update the server to review remote docs".into());
        } else if self.remote.pending.is_some() {
            self.said = Some("A doc is being read already. Wait for it, then try again".into());
        } else if self.over().is_none() {
            self.prompt = Some((super::go_to_line::Prompt::Remote, Default::default()));
        }
    }

    pub(super) fn remote_press(&mut self, replica: &Replica, press: Press) -> Vec<Out> {
        if matches!(press, Press::Browser(_)) {
            return self.act_on(replica, SHELL, Action::Remote(press));
        }
        if self.remote.pending.is_some() {
            self.said = Some("A doc is being read already. Wait for it, then try again".into());
            return Vec::new();
        }
        self.remote.sync = if let Press::Sync(id) = press {
            Some(id)
        } else {
            None
        };
        let out = self.act_on(replica, SHELL, Action::Remote(press));
        self.remote.pending = Some(self.serial);
        out
    }

    pub(super) fn take_remote(&mut self, replica: &Replica, snapshot: bool) -> Vec<Out> {
        if snapshot {
            self.remote = Part::default();
        }
        let docs = replica.shell.remote.as_ref();
        self.remote.tabs = docs.map(|d| d.tabs.clone()).unwrap_or_default();
        let Some(read) = docs
            .and_then(|d| d.read.as_ref())
            .filter(|read| self.remote.pending == Some(read.serial))
        else {
            return Vec::new();
        };
        match &read.stage {
            Stage::Reading => {
                let what = if self.remote.sync.is_some() {
                    "Syncing"
                } else {
                    "Reading"
                };
                self.said = Some(format!("{what} the doc with Claude Code"));
                return Vec::new();
            }
            Stage::Pick(servers) => self.remote.pick = Some((read.serial, servers.clone())),
            Stage::Failed(why) => self.said = Some(why.clone()),
            Stage::Done { open, notice } => {
                self.said = Some(notice.clone());
                if let Some(path) = open {
                    self.remote.refused(read.serial);
                    self.side.show(Panel::Comments, self.compact());
                    self.side.focused = false;
                    return self.open(replica, path.clone());
                }
            }
        }
        self.remote.refused(read.serial);
        Vec::new()
    }

    pub(super) fn remote_menu(&mut self, measure: &dyn Measure) {
        let Some((request, servers)) = self.remote.pick.take() else {
            return;
        };
        let mut items = vec![Item::heading("Read remote docs through")];
        for server in servers {
            items.push(Item::new(
                server.clone(),
                LinkPick::Remote(Press::Through { request, server }),
            ));
        }
        let at = (self.layout().tabs.x + 2, 2);
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, items, measure, screen);
        menu.selected = Some(1);
        self.menu = Some(menu);
    }

    pub(super) fn remote_tab(&self) -> Option<&Doc> {
        let id = self.file()?;
        self.remote.tabs.iter().find(|t| t.id == id)
    }

    /// The rows between the tabs and the file: a remote doc's strip, or the file's path
    /// where there's room for it, as on frames.
    pub(super) fn strip_row(&self) -> u16 {
        let remote = self.size.1 >= 5 && self.remote_tab().is_some();
        let path = self.size.1 >= PATH_ROWS
            && !self.compact()
            && self.over().is_none()
            && self.file().is_some();
        u16::from(remote || path)
    }

    /// Where the file in front is, on the row under the tabs, unless it's a remote doc, whose
    /// row says where it's from.
    pub(super) fn draw_path(
        &self,
        replica: &Replica,
        grid: &mut Grid,
        tabs: Rect,
        measure: &dyn Measure,
    ) {
        if self.strip_row() == 0 || self.remote_tab().is_some() {
            return;
        }
        let style = self.theme.breadcrumb;
        grid.fill(Rect::new(tabs.x, 1, tabs.w, 1), style);
        // A page reads as a document, so it has its tools in place of a path.
        if let Some(row) = self.page_tools_row(replica) {
            self.draw_page_tools(replica, grid, row);
            return;
        }
        let switch = self.page_switch(replica);
        // Up to the button that shows the page, where there is one.
        let right = switch.map_or(tabs.right(), |(button, _)| button.x);
        let page = self.page_in_use(replica).is_some();
        let path = (self.file().filter(|_| !page))
            .and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id))
            .map(|t| {
                // A PDF's own bar already names the file. The server may
                // use a different path separator from this window.
                let path = if t.preview == Some(cellix_wire::preview::Kind::Pdf) {
                    t.path
                        .rsplit_once(['/', '\\'])
                        .map_or("", |(parent, _)| parent)
                } else {
                    &t.path
                };
                path_words(path, tabs, right, measure)
            });
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            let x = f32::from(tabs.x) + 1.5;
            grid.label_at(x, tabs.x + 2, 1, &path, style, right, PATH_TEXT);
        }
        if let Some(button) = switch {
            let look = (&self.theme, measure);
            crate::toolbar::draw_page_switch(grid, button, self.hover, look);
        }
    }

    pub(super) fn draw_remote(&self, grid: &mut Grid, tabs: Rect, measure: &dyn Measure) {
        let Some(tab) = self.remote_tab().filter(|_| self.strip_row() != 0) else {
            return;
        };
        remote::Strip {
            server: &tab.server,
            reader: "Claude Code",
            version: &tab.version,
            synced: tab.synced,
            others: tab.others as usize,
            syncing: self.remote.sync == Some(tab.id),
        }
        .draw(
            grid,
            Rect::new(tabs.x, 1, tabs.w, 1),
            self.hover,
            measure,
            &self.theme,
        );
    }

    pub(super) fn end_remote_review(
        &mut self,
        replica: &Replica,
        document: Doc,
        revision: u64,
    ) -> Vec<Out> {
        if self.remote_tab() != Some(&document)
            || replica
                .comments
                .as_ref()
                .is_none_or(|c| c.revision != revision)
        {
            self.said = Some("The review changed. Check it again".into());
            return Vec::new();
        }
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            revision,
            Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::AskReview {
                    document,
                    action: cellix_wire::comments::ReviewAction::End,
                },
            },
        )]
    }

    pub(super) fn remote_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        else {
            return None;
        };
        if *y as u16 != 1 || self.strip_row() == 0 {
            return None;
        }
        let id = self.remote_tab()?.id;
        let x = *x as u16;
        let tabs = self.layout().tabs;
        let (button, _, at) = remote::buttons(tabs, measure)
            .into_iter()
            .find(|(_, cells, at)| x >= *at && x < *at + cells.chars().count() as u16)?;
        match button {
            SYNC => Some(self.remote_press(replica, Press::Sync(id))),
            OPEN_IN_BROWSER => Some(self.remote_press(replica, Press::Browser(id))),
            _ => {
                let screen = Rect::new(0, 0, self.size.0, self.size.1);
                let mut items = vec![Item::new(
                    "Read Through Another Server…",
                    LinkPick::Remote(Press::Choose),
                )];
                if replica.minor >= cellix_wire::comments::POST_SINCE
                    && let Some(shown) = &replica.comments
                {
                    items.push(Item::new(
                        "End Review",
                        LinkPick::EndReview(self.remote_tab()?.clone(), shown.revision),
                    ));
                }
                // Keep the menu over its own document so the comment beside it stays readable.
                let at = at.min(tabs.right().saturating_sub(Menu::width(&items, measure)));
                self.menu = Some(Menu::new((at, 2), items, measure, screen));
                Some(Vec::new())
            }
        }
    }
}
