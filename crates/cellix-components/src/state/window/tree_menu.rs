//! The Explorer's right-click menu: new files and folders, and what's done with those chosen.

use cellix_input::Command;
use cellix_render::{Measure, Rect};
use cellix_wire::explorer::{Press, SINCE};
use cellix_wire::files::Open;
use cellix_wire::state::{Action, TREE};

use super::go_to_line::Prompt;
use super::link_menu::LinkPick;
use super::{Hit, Out, Window};
use crate::field::TextBox;
use crate::menu::{Item, Menu};
use crate::state::replica::Replica;

/// What a row of the menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    NewFile(String),
    NewFolder(String),
    Rename(String),
    Receive(String),
    Press(Press),
}

/// Whether the palette's command is about what the Explorer has chosen.
pub(super) fn on_explorer(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        CopyFile | CutFile | PasteFiles | SaveToLocal | ReceiveFiles
    )
}

/// The folder a path is in, empty for the workspace's own.
fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// Whether a browser shows the file as a page.
pub(super) fn is_page(path: &str) -> bool {
    let kind = (name_of(path).rsplit_once('.')).map(|(_, kind)| kind.to_lowercase());
    matches!(kind.as_deref(), Some("html" | "htm" | "xhtml" | "svg"))
}

impl Window {
    /// Opens the menu for a right click in the Explorer: on a row, for what's chosen with it,
    /// and elsewhere for the workspace's folder.
    pub(super) fn tree_menu(
        &mut self,
        replica: &Replica,
        (x, y): (f32, f32),
        measure: &dyn Measure,
    ) -> bool {
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        let inside = self.tree.area.is_some_and(|area| area.contains(at.0, at.1));
        if replica.minor < SINCE || !inside {
            return false;
        }
        let row = match self.hit(at.0, at.1) {
            Some(Hit::Entry(row)) => self.tree.secondary(replica, row),
            _ => None,
        };
        let items = self.tree_items(replica, row);
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        self.menu = Some(Menu::new(at, items, measure, screen));
        true
    }

    fn tree_items(&self, replica: &Replica, row: Option<super::tree::Item>) -> Vec<Item<LinkPick>> {
        let facts = replica.explorer;
        let entry = row.is_some();
        let (target, folder) = row.map_or((String::new(), true), |r| (r.path, r.dir));
        let targets = match entry {
            true => self.tree.selection(),
            false => Vec::new(),
        };
        let dir = match folder {
            true => target.clone(),
            false => folder_of(&target).to_string(),
        };
        let one = targets.len() <= 1;
        // Only files are copied yet: a folder among them is left out of the copy.
        let shown = self.tree.items(replica);
        let files: Vec<String> = (targets.iter())
            .filter(|path| shown.iter().any(|i| !i.dir && i.path == **path))
            .cloned()
            .collect();
        let delete = match targets.len() {
            0 | 1 => "Delete".to_string(),
            rows => format!("Delete {rows} Items"),
        };
        let files_named = |what: &str| match files.len() {
            0 | 1 => format!("{what} File"),
            n => format!("{what} {n} Files"),
        };
        let pick = |pick| LinkPick::Explorer(pick);
        let press = |press| LinkPick::Explorer(Pick::Press(press));
        let copy = |cut| {
            let paths = files.clone();
            press(Press::Copy { paths, cut })
        };
        let paths = |relative| {
            let paths = if entry {
                targets.clone()
            } else {
                vec![String::new()]
            };
            press(Press::Paths { paths, relative })
        };
        let mut items = vec![
            Item::new("New File", pick(Pick::NewFile(dir.clone()))),
            Item::new("New Folder", pick(Pick::NewFolder(dir.clone()))),
            Item::new("Rename", pick(Pick::Rename(target.clone())))
                .after_rule()
                .when(entry && one),
            Item::new(delete, press(Press::Delete(targets.clone()))).when(entry),
            Item::new(files_named("Copy"), copy(false))
                .after_rule()
                .when(!files.is_empty()),
            Item::new(files_named("Cut"), copy(true)).when(!files.is_empty()),
            Item::new("Save to Local", press(Press::SaveToLocal(target.clone())))
                .when(entry && one && !folder),
            Item::new("Receive Files…", pick(Pick::Receive(dir.clone()))).when(one && folder),
            Item::new("Paste Files", press(Press::Paste(dir))).when(facts.held),
            Item::new("Copy Path", paths(false)).after_rule(),
            Item::new("Copy Relative Path", paths(true)),
        ];
        // What opens on the window's own computer is offered to a window that can.
        if facts.opens && one {
            let offer = |open| {
                let path = target.clone();
                press(Press::Offer { open, path })
            };
            items.push(
                Item::new("Reveal in Finder", offer(Open::Reveal))
                    .after_rule()
                    // A folder on another machine isn't copied down to be shown.
                    .when(entry && !(facts.remote && folder)),
            );
            items.push(Item::new("Open with Default App", offer(Open::DefaultApp)).when(!folder));
            if is_page(&target) && !folder {
                items.push(Item::new("Open in Browser", offer(Open::Browser)));
            }
            if facts.remote {
                items.push(Item::new("Download…", offer(Open::Download)).when(entry));
            }
        }
        items
    }

    pub(super) fn pick_explorer(&mut self, replica: &Replica, pick: Pick) -> Vec<Out> {
        let (prompt, path, name) = match pick {
            Pick::NewFile(dir) => (Prompt::NewFile, dir, String::new()),
            Pick::NewFolder(dir) => (Prompt::NewFolder, dir, String::new()),
            Pick::Rename(path) => {
                let name = name_of(&path).to_string();
                (Prompt::RenameFile, path, name)
            }
            // A terminal that takes none says so before it asks for a name.
            Pick::Receive(dir) if !replica.explorer.transfers => {
                let local = String::new();
                let press = Press::Receive { dir, local };
                return self.act_on(replica, TREE, Action::Explorer(press));
            }
            Pick::Receive(dir) => (Prompt::Receive, dir, String::new()),
            Pick::Press(press) => {
                if let Press::Paste(dir) = &press {
                    self.tree.open_at(replica, dir);
                }
                return self.act_on(replica, TREE, Action::Explorer(press));
            }
        };
        self.tree.naming = path;
        self.prompt = Some((prompt, TextBox::new(name)));
        Vec::new()
    }

    /// The palette's commands on what the Explorer has chosen. None for any other, and with a
    /// server that has none of its menu.
    pub(super) fn explorer_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        if !on_explorer(command) || replica.minor < SINCE {
            return None;
        }
        let chosen = self.tree.selection();
        let shown = self.tree.items(replica);
        let folder = |path: &str| shown.iter().any(|i| i.dir && i.path == path);
        let none = match command {
            Command::CopyFile | Command::CutFile | Command::SaveToLocal => {
                "Choose a file in the Explorer first"
            }
            Command::PasteFiles => "Choose a folder in the Explorer to paste into",
            _ => "Choose the folder to receive into first",
        };
        let Some(path) = chosen.last().cloned() else {
            self.said = Some(none.into());
            return Some(Vec::new());
        };
        let dir = match folder(&path) {
            true => path.clone(),
            false => folder_of(&path).to_string(),
        };
        let pick = match command {
            Command::CopyFile | Command::CutFile => {
                let paths: Vec<String> = chosen.into_iter().filter(|p| !folder(p)).collect();
                if paths.is_empty() {
                    self.said = Some("Only regular files can be copied yet".into());
                    return Some(Vec::new());
                }
                let cut = command == Command::CutFile;
                Pick::Press(Press::Copy { paths, cut })
            }
            Command::PasteFiles => Pick::Press(Press::Paste(dir)),
            Command::SaveToLocal => Pick::Press(Press::SaveToLocal(path)),
            _ => Pick::Receive(dir),
        };
        Some(self.pick_explorer(replica, pick))
    }

    /// The name typed for a new file or folder, or for the one renamed.
    pub(super) fn name_entry(
        &mut self,
        replica: &Replica,
        prompt: Prompt,
        name: String,
    ) -> Vec<Out> {
        let path = std::mem::take(&mut self.tree.naming);
        if name.is_empty() {
            return Vec::new();
        }
        let press = match prompt {
            Prompt::Receive => Press::Receive {
                dir: path,
                local: name,
            },
            Prompt::RenameFile => Press::Rename { path, name },
            _ => {
                self.tree.open_at(replica, &path);
                let folder = matches!(prompt, Prompt::NewFolder);
                let dir = path;
                Press::New { dir, name, folder }
            }
        };
        let mut out = Vec::new();
        if matches!(press, Press::New { folder: false, .. }) {
            // The file comes in front of Compass's page or Review's, which closes.
            out.extend(self.close_compass(replica));
            out.extend(self.close_setup(replica));
            out.extend(self.close_review(replica));
        }
        out.extend(self.act_on(replica, TREE, Action::Explorer(press)));
        out
    }
}
