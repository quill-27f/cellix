//! The Explorer's tree in a state window's sidebar (#115 step 4): the workspace's folders as
//! the window holds them, each opened folder watched and its rows under it, drawn by the
//! same `tree` drawing a frame window's Explorer uses. A press on a folder opens or closes
//! it, and one on a file asks the server to open it.

use std::collections::HashSet;

use cellix_render::{Grid, Rect, region};
use cellix_wire::state::{ObjectId, TREE, Watch};

use super::{FootItem, Hit};
use crate::look::Look;
use crate::start_page::Do;
use crate::state::replica::Replica;
use crate::tree::{self as drawn, HEADER_ROWS};

/// One row of the tree, as the folders held give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// From the workspace's folder, with "/" between names.
    pub path: String,
    pub name: String,
    pub depth: u16,
    pub dir: bool,
    /// A folder's identity, to watch it by; 0 for a file.
    pub id: ObjectId,
    pub ignored: bool,
    pub status: Option<char>,
    /// A folder the person opened.
    pub open: bool,
}

/// What a press on a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// A folder opened or closed: the watches change.
    Folder,
    /// A file to open, by its path from the workspace's folder.
    File(String),
}

#[derive(Debug, Default)]
pub struct Tree {
    /// Folders the person opened, besides the workspace's own, which is always open.
    open: HashSet<ObjectId>,
    /// The folders watched, as last asked for.
    watched: Vec<ObjectId>,
    /// The first row shown.
    pub top: usize,
    /// The row in focus: the one a plain press chose, or the last one Ctrl or Shift pressed,
    /// by its path, so a change to the folders keeps it.
    pub focus: Option<String>,
    /// The rows chosen together with Ctrl and Shift, as VS Code's tree has them, in the order
    /// chosen. Empty while the selection is the focused row alone.
    pub chosen: Vec<String>,
    /// Where a Shift press's range starts: the row last pressed without Shift.
    anchor: Option<String>,
    /// The rows' paths as last drawn, from `top`, for a press to find its row by.
    drawn: Vec<String>,
    /// Where it was last drawn; none while another view has the sidebar.
    pub area: Option<Rect>,
    /// The folder a new name goes in, or what's renamed, while its name is asked.
    pub naming: String,
    /// A file to bring into view, as the folders over it are listed.
    revealing: Option<String>,
}

impl Tree {
    /// Every row, folders opened shown with what they hold, as held.
    pub fn items(&self, replica: &Replica) -> Vec<Item> {
        let mut items = Vec::new();
        self.list(replica, TREE, 0, &mut items);
        items
    }

    fn list(&self, replica: &Replica, id: ObjectId, depth: u16, items: &mut Vec<Item>) {
        let Some(folder) = replica.folder(id) else {
            return;
        };
        for entry in &folder.entries {
            let path = if folder.path.is_empty() {
                entry.name.clone()
            } else {
                format!("{}/{}", folder.path, entry.name)
            };
            let open = entry.dir && self.open.contains(&entry.id);
            items.push(Item {
                path,
                name: entry.name.clone(),
                depth,
                dir: entry.dir,
                id: entry.id,
                ignored: entry.ignored,
                status: entry.status,
                open,
            });
            if open {
                self.list(replica, entry.id, depth + 1, items);
            }
        }
    }

    /// Chooses the file at `path` and brings it into view, its folders opened.
    pub fn reveal(&mut self, path: String) {
        self.revealing = Some(path);
    }

    /// Opens what's listed of the folders over the file to reveal, and then finds it. One
    /// that isn't in the tree, as a file outside the project, leaves nothing chosen.
    fn find_revealed(&mut self, replica: &Replica) {
        let Some(path) = self.revealing.take() else {
            return;
        };
        self.chosen.clear();
        self.focus = None;
        loop {
            let items = self.items(replica);
            if let Some(at) = items.iter().position(|i| i.path == path) {
                self.focus = Some(path.clone());
                self.anchor = Some(path);
                let rows = self.area.map_or(0, Self::rows);
                if at < self.top || at >= self.top + rows {
                    self.top = at.saturating_sub(rows / 2);
                }
                return;
            }
            let over = |i: &&Item| {
                let inside = path.strip_prefix(i.path.as_str());
                i.dir && inside.is_some_and(|rest| rest.starts_with('/'))
            };
            let closed = items.iter().filter(over).find(|i| !i.open).map(|i| i.id);
            if let Some(id) = closed {
                self.open.insert(id);
                continue;
            }
            // The last of them isn't listed yet, or the whole tree: it's looked for again then.
            let waits = match items.iter().rfind(over) {
                Some(folder) => replica.folder(folder.id).is_none(),
                None => replica.folder(TREE).is_none(),
            };
            self.revealing = waits.then_some(path);
            return;
        }
    }

    /// Watches the workspace's folder and each opened one still in the tree, and lets go of
    /// the others: a folder inside one closed is let go with it, and comes back open when
    /// that one opens again.
    pub fn watch(&mut self, replica: &mut Replica) -> Vec<Watch> {
        self.find_revealed(replica);
        let mut wanted = vec![TREE];
        wanted.extend(
            (self.items(replica).iter())
                .filter(|i| i.open)
                .map(|i| i.id),
        );
        let mut out = Vec::new();
        for id in std::mem::take(&mut self.watched) {
            if wanted.contains(&id) {
                self.watched.push(id);
            } else {
                out.push(replica.unwatch_folder(id));
            }
        }
        for id in wanted {
            if !self.watched.contains(&id) {
                self.watched.push(id);
                out.push(replica.watch_folder(id));
            }
        }
        out
    }

    /// Lets go of the rows chosen, in focus or anchoring a Shift range whose folder's listing
    /// no longer has them, so a file deleted and made again under its name isn't chosen still.
    /// A row under a folder closed, or not listed yet, is kept: the window can't see it.
    pub fn forget_gone(&mut self, replica: &Replica) {
        let items = self.items(replica);
        let gone = |path: &str| -> bool {
            if items.iter().any(|i| i.path == path) {
                return false;
            }
            // The nearest folder above it that is a row, or the workspace's own, says.
            let mut at = path;
            loop {
                let Some((parent, _)) = at.rsplit_once('/') else {
                    return replica.folder(TREE).is_some();
                };
                if let Some(item) = items.iter().find(|i| i.path == parent) {
                    return item.open && replica.folder(item.id).is_some();
                }
                at = parent;
            }
        };
        self.chosen.retain(|p| !gone(p));
        if self.focus.as_deref().is_some_and(gone) {
            self.focus = self.chosen.last().cloned();
        }
        if self.anchor.as_deref().is_some_and(gone) {
            self.anchor = None;
        }
    }

    /// Rows `area` shows under its header.
    fn rows(area: Rect) -> usize {
        usize::from(area.h.saturating_sub(HEADER_ROWS))
    }

    /// Moves the rows by `by`, keeping the last row reachable.
    pub fn scroll(&mut self, replica: &Replica, by: isize) {
        let last = self.items(replica).len().saturating_sub(1) as isize;
        self.top = (self.top as isize + by).clamp(0, last.max(0)) as usize;
    }

    /// Draws the header and the rows into `area`, and keeps where each row is pressed.
    pub fn draw(
        &mut self,
        look: Look,
        replica: &Replica,
        area: Rect,
        (hover, new_keys): (Option<(u16, u16)>, Option<&str>),
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let shell = &replica.shell;
        let header = (shell.root.as_str(), shell.branch.as_deref());
        drawn::draw_header(look, area, header, (hover, false), grid);
        let shown = drawn::header_layout(area, header.0, header.1, look.measure);
        hits.extend(
            shown
                .branch_cells(area.y)
                .map(|at| (at, Hit::Foot(FootItem::Branch))),
        );
        let items = self.items(replica);
        let offers = replica.minor >= cellix_wire::start_page::SINCE;
        if items.is_empty() && replica.folder(TREE).is_some() && offers {
            drawn::draw_empty(look, area, new_keys, hover, grid);
            let rows = drawn::empty_rows(area);
            hits.extend(rows.map(|(row, (_, command))| (row, Hit::Start(Do::Run(command)))));
        }
        self.top = self.top.min(items.len().saturating_sub(1));
        let shown = &items[self.top.min(items.len())..];
        let shown = &shown[..shown.len().min(Self::rows(area))];
        let rows: Vec<drawn::Row> = (shown.iter())
            .map(|item| drawn::Row {
                name: &item.name,
                depth: item.depth,
                dir: item.dir,
                open: item.open,
                ignored: item.ignored,
                status: item.status,
                chosen: self.is_chosen(&item.path),
                // With rows chosen together, the focused one has a line round it.
                ringed: !self.chosen.is_empty() && self.focus.as_ref() == Some(&item.path),
                key: region::key(("explorer", &item.path)),
            })
            .collect();
        drawn::draw_rows(look, area, &rows, hover, grid);
        self.drawn = shown.iter().map(|item| item.path.clone()).collect();
        self.area = Some(area);
        for row in 0..shown.len() {
            let y = area.y + HEADER_ROWS + row as u16;
            hits.push((Rect::new(area.x, y, area.w, 1), Hit::Entry(row)));
        }
    }

    /// Whether the row at `path` is in the selection.
    pub fn is_chosen(&self, path: &str) -> bool {
        if self.chosen.is_empty() {
            return self.focus.as_deref() == Some(path);
        }
        self.chosen.iter().any(|p| p == path)
    }

    /// What's selected, in the order chosen: the rows chosen together, or the focused row.
    pub fn selection(&self) -> Vec<String> {
        if self.chosen.is_empty() {
            return self.focus.iter().cloned().collect();
        }
        self.chosen.clone()
    }

    /// A right click on the row `row` of the last draw, which it gives back. As in VS Code, one
    /// on a row in the selection keeps it, and one outside chooses that row alone.
    pub fn secondary(&mut self, replica: &Replica, row: usize) -> Option<Item> {
        let path = self.drawn.get(row)?;
        let item = self.items(replica).into_iter().find(|i| i.path == *path)?;
        if !self.is_chosen(&item.path) {
            self.chosen.clear();
            self.anchor = Some(item.path.clone());
        }
        self.focus = Some(item.path.clone());
        Some(item)
    }

    /// Opens the folder at `path`, as something was just put in it.
    pub fn open_at(&mut self, replica: &Replica, path: &str) {
        let items = self.items(replica);
        if let Some(item) = items.iter().find(|i| i.dir && i.path == path) {
            self.open.insert(item.id);
        }
    }

    /// A press on the row `row` of the last draw. A plain press chooses it alone, and opens or
    /// closes a folder or says which file to open. As in VS Code, Ctrl puts the row in the
    /// selection or takes it out, and Shift selects the rows from the last one pressed without
    /// it; neither opens anything. Nothing where that row has gone since.
    pub fn press(
        &mut self,
        replica: &Replica,
        row: usize,
        (ctrl, shift): (bool, bool),
    ) -> Option<Pressed> {
        self.revealing = None;
        let path = self.drawn.get(row)?;
        let items = self.items(replica);
        let at = items.iter().position(|i| &i.path == path)?;
        let item = &items[at];
        if ctrl {
            if self.chosen.is_empty() {
                self.chosen = self.selection();
            }
            match self.chosen.iter().position(|p| *p == item.path) {
                Some(i) => {
                    self.chosen.remove(i);
                }
                None => self.chosen.push(item.path.clone()),
            }
            // Ctrl on the last row chosen leaves nothing chosen, as in VS Code.
            self.focus = (!self.chosen.is_empty()).then(|| item.path.clone());
            self.anchor = Some(item.path.clone());
            return None;
        }
        if shift {
            let from = (self.anchor.as_ref().or(self.focus.as_ref()))
                .and_then(|a| items.iter().position(|i| i.path == *a))
                .unwrap_or(at);
            if self.anchor.is_none() {
                self.anchor = Some(items[from].path.clone());
            }
            let (start, end) = (from.min(at), from.max(at));
            self.chosen = items[start..=end].iter().map(|i| i.path.clone()).collect();
            self.focus = Some(item.path.clone());
            return None;
        }
        self.focus = Some(item.path.clone());
        self.chosen.clear();
        self.anchor = Some(item.path.clone());
        if !item.dir {
            return Some(Pressed::File(item.path.clone()));
        }
        if !self.open.remove(&item.id) {
            self.open.insert(item.id);
        }
        Some(Pressed::Folder)
    }
}
