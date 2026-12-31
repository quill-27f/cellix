//! The folder finder: the workspace lists the folders of its own machine for what's typed,
//! and this window keeps what's typed, the row picked and the choices ticked. A late answer
//! never takes the place of a newer one, and Enter waits for the rows it was typed for.

use super::{Entry, Open, Out, Replica, Row, Window, palette};
use crate::state::replica::Applied;
use cellix_input::{Command, Key as InputKey};
use cellix_wire::folders::{List, Press, Row as FolderRow, SINCE, Starts, THIS_FOLDER};
use cellix_wire::state::{Action, SHELL};

#[derive(Debug, Default)]
pub(super) struct Folders {
    pub list: Option<List>,
    pub enter: bool,
    /// The serial of the search for what's typed now, None while it's still to be sent.
    search: Option<u64>,
    asked: bool,
    picking: Option<u64>,
    starts: Starts,
    /// Ticking a choice lists the same rows again: the pick stays on it.
    keep: bool,
}

impl Folders {
    pub fn changed(&mut self) {
        (self.search, self.enter, self.keep) = (None, false, false);
    }

    /// Whether the rows shown are for what's typed.
    pub fn current(&self) -> bool {
        self.picking.is_none()
            && (self.list.as_ref()).is_some_and(|list| Some(list.search) == self.search)
    }

    pub fn row(&self, index: usize, typed: &str, theme: &crate::theme::Theme) -> Row {
        match &self.list.as_ref().unwrap().rows[index] {
            FolderRow::Note(words) => Row::Note(words.clone()),
            row => Row::Pick(palette::folder_parts(row, typed, theme)),
        }
    }
}

impl Open {
    pub(super) fn picked_folder(&self) -> Option<&FolderRow> {
        let Entry::Folder(index) = self.current()? else {
            return None;
        };
        self.folders.as_ref()?.list.as_ref()?.rows.get(index)
    }

    /// Tab goes into the folder picked.
    pub(super) fn enter_folder(&mut self) {
        let into = match self.picked_folder() {
            Some(FolderRow::Folder { written, note, .. }) if note != THIS_FOLDER => {
                format!("{written}/")
            }
            _ => return,
        };
        if self.folders.as_ref().is_some_and(|f| f.current()) {
            self.query.set(into);
            self.filter();
        }
    }

    fn show_folders(&mut self, next: &List) {
        let Some(folders) = &mut self.folders else {
            return;
        };
        if folders.search != Some(next.search) || folders.picking.is_some() {
            return;
        }
        folders.list = Some(next.clone());
        let keep = std::mem::take(&mut folders.keep);
        self.items = (next.rows.iter().enumerate())
            .map(|(i, row)| match row {
                FolderRow::Gap => Entry::Gap,
                FolderRow::Note(_) => Entry::FolderNote(i),
                _ => Entry::Folder(i),
            })
            .collect();
        self.matches = (0..self.items.len()).collect();
        if !keep {
            (self.selected, self.top) = (next.selected as usize, 0);
        }
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
        self.show_picked();
    }
}

impl Window {
    pub(super) fn open_folders(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            self.said = Some("Update the server to open another folder from here".into());
            return Vec::new();
        }
        self.palette.open = Some(Open {
            folders: Some(Box::default()),
            ..Open::default()
        });
        self.watch_folders(replica)
    }

    /// Searches for what's typed, and does what Enter was pressed for once its rows are here.
    pub(in crate::state::window) fn watch_folders(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(open) = self.palette.open.as_mut() else {
            return Vec::new();
        };
        let picked = open.picked_folder().cloned();
        let row = open.current();
        let Some(folders) = open.folders.as_mut().filter(|f| f.picking.is_none()) else {
            return Vec::new();
        };
        if folders.current() && std::mem::take(&mut folders.enter) {
            match picked {
                // It says why on its row, and stays for another try.
                Some(FolderRow::Cant { .. }) => return Vec::new(),
                Some(FolderRow::Git(on)) => {
                    folders.starts.git = !on;
                    (folders.search, folders.keep) = (None, true);
                }
                Some(FolderRow::Harness(on)) => {
                    folders.starts.harness = !on;
                    (folders.search, folders.keep) = (None, true);
                }
                _ => {
                    let row = match row {
                        Some(Entry::Folder(index)) => Some(index as u32),
                        _ => None,
                    };
                    let search = folders.search.unwrap_or_default();
                    folders.picking = Some(self.serial + 1);
                    let press = Press::Pick { search, row };
                    return self.act_on(replica, SHELL, Action::Folders(press));
                }
            }
        }
        if folders.search.is_some() {
            return Vec::new();
        }
        folders.search = Some(self.serial + 1);
        let press = Press::Search {
            fresh: !std::mem::replace(&mut folders.asked, true),
            text: open.query.text().to_owned(),
            starts: folders.starts,
        };
        self.act_on(replica, SHELL, Action::Folders(press))
    }

    /// A pick that was refused closes the finder too, as on frames: why is said at the foot.
    pub(in crate::state::window) fn folders_reply(&mut self, serial: u64) {
        let folders = self.palette.open.as_ref().and_then(|o| o.folders.as_ref());
        if folders.is_some_and(|f| f.picking == Some(serial)) {
            self.palette.close();
        }
    }

    pub(in crate::state::window) fn take_folders(&mut self, replica: &Replica, applied: &Applied) {
        let Some(open) = self.palette.open.as_mut().filter(|o| o.folders.is_some()) else {
            return;
        };
        if applied.snapshot {
            // Search again after a resync. A pick is never sent twice.
            let folders = open.folders.as_mut().unwrap();
            folders.changed();
            (folders.asked, folders.picking) = (false, None);
            return;
        }
        // What was picked is done once the server is past it.
        let picking = open.folders.as_ref().and_then(|f| f.picking);
        if picking.is_some_and(|serial| replica.through >= serial) {
            self.palette.close();
            return;
        }
        if let Some(list) = &applied.folder_list {
            open.show_folders(list);
        }
    }

    /// Open Folder…, None for any other command.
    pub(super) fn folder_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        (command == Command::OpenWorkspace).then(|| self.open_folders(replica))
    }
}

/// Whether a key goes into a folder rather than to the field.
pub(super) fn goes_in(key: InputKey) -> bool {
    key == InputKey::Tab
}
