//! The Explorer's tree in a state window's sidebar (#115 step 4): the workspace's folders as
//! the window holds them, each opened folder watched and its rows under it, drawn by the
//! same `tree` drawing a frame window's Explorer uses. A press on a folder opens or closes
//! it, and one on a file asks the server to open it.

use std::collections::HashSet;

use cellix_render::{Grid, Rect, region};
use cellix_wire::state::{ObjectId, TREE, Watch};

use super::Hit;
use crate::look::Look;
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
    /// The row chosen, by its path, so a change to the folders keeps it.
    pub chosen: Option<String>,
    /// The rows' paths as last drawn, from `top`, for a press to find its row by.
    drawn: Vec<String>,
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

    /// Watches the workspace's folder and each opened one still in the tree, and lets go of
    /// the others: a folder inside one closed is let go with it, and comes back open when
    /// that one opens again.
    pub fn watch(&mut self, replica: &mut Replica) -> Vec<Watch> {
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
        hover: Option<(u16, u16)>,
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let shell = &replica.shell;
        let header = (shell.root.as_str(), shell.branch.as_deref());
        drawn::draw_header(look, area, header, (hover, false), grid);
        let items = self.items(replica);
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
                chosen: self.chosen.as_deref() == Some(item.path.as_str()),
                ringed: false,
                key: region::key(("explorer", &item.path)),
            })
            .collect();
        drawn::draw_rows(look, area, &rows, hover, grid);
        self.drawn = shown.iter().map(|item| item.path.clone()).collect();
        for row in 0..shown.len() {
            let y = area.y + HEADER_ROWS + row as u16;
            hits.push((Rect::new(area.x, y, area.w, 1), Hit::Entry(row)));
        }
    }

    /// A press on the row `row` of the last draw: chooses it, and opens or closes a folder,
    /// or says which file to open. Nothing where that row has gone since.
    pub fn press(&mut self, replica: &Replica, row: usize) -> Option<Pressed> {
        let path = self.drawn.get(row)?;
        let items = self.items(replica);
        let item = items.iter().find(|i| &i.path == path)?;
        self.chosen = Some(item.path.clone());
        if !item.dir {
            return Some(Pressed::File(item.path.clone()));
        }
        if !self.open.remove(&item.id) {
            self.open.insert(item.id);
        }
        Some(Pressed::Folder)
    }
}
