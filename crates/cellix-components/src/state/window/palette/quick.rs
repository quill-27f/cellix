//! Quick Open owns a query and selection in this window. A late reply cannot
//! replace newer matches, reopen a dismissed picker, or choose another row.

use super::{Entry, Open, Out, Replica, Row, TextBox, Window, palette};
use crate::state::replica::Applied;
use cellix_wire::state::{Action, QUICK_SINCE, Quick, QuickList, QuickRow, SHELL};

#[derive(Debug, Default)]
pub(super) struct Files {
    pub list: Option<QuickList>,
    pub enter: bool,
    pub pasted: bool,
    search: Option<u64>,
    picking: Option<u64>,
    requesting: bool,
}

pub(super) fn path_parts(label: &str, needle: &str, folder: bool) -> palette::Parts {
    let mut parts = palette::Parts::default();
    palette::name_file(&mut parts, label, needle);
    let name = &parts.words;
    parts.icon = Some(if folder {
        (
            cellix_render::Icon::FolderFilled,
            "▸",
            crate::icons::folder_color(name),
        )
    } else {
        (
            crate::icons::file_icon(name),
            "▪",
            crate::icons::file_color(name),
        )
    });
    parts
}

impl Files {
    pub fn changed(&mut self) {
        *self = Self::default();
    }

    pub fn row(&self, index: usize, picked: bool, theme: &crate::theme::Theme) -> Row {
        let list = self.list.as_ref().unwrap();
        let mut parts = palette::Parts::default();
        match &list.rows[index] {
            QuickRow::File { label, .. } => {
                parts = path_parts(label, &list.needle, false);
                if picked {
                    parts.far = list.place.clone();
                }
            }
            QuickRow::Line { label, .. } => parts.words = label.clone(),
            QuickRow::Symbol {
                name,
                kind,
                detail,
                far,
                ..
            } => {
                parts.words = name.clone();
                parts.hits = palette::picked_out(&list.needle, name, false);
                parts.icon = Some(palette::kind_icon(*kind, theme));
                parts.aside = detail.clone();
                parts.far = far.clone();
            }
            _ => unreachable!("headings have their own entries"),
        }
        Row::Pick(parts)
    }
}

impl Open {
    fn show_files(&mut self, next: &QuickList) {
        let Some(files) = &mut self.files else {
            return;
        };
        if files.search != Some(next.search) || files.picking.is_some() {
            return;
        }
        let from = next.from as usize;
        let selected = files
            .list
            .as_ref()
            .and_then(|list| list.rows.get(self.selected))
            .cloned();
        if from == 0 {
            if files.pasted && self.query != next.query {
                self.query.set(next.query.clone());
            }
            self.items.clear();
            self.matches.clear();
            files.list = Some(next.clone());
        } else if let Some(list) = files.list.as_mut().filter(|l| l.rows.len() == from) {
            list.rows.extend_from_slice(&next.rows);
            list.more = next.more;
        } else {
            return;
        }
        files.requesting = false;
        for (i, row) in next.rows.iter().enumerate() {
            self.items.push(match row {
                QuickRow::Gap => Entry::Gap,
                QuickRow::Recent => Entry::Header("RECENTLY OPENED"),
                QuickRow::Files => Entry::Header("FILES"),
                _ => Entry::File(from + i),
            });
            self.matches.push(from + i);
        }
        if from == 0
            && let Some(row) = selected
            && let Some(index) = next.rows.iter().position(|r| *r == row)
        {
            self.selected = index;
        }
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
        if self.matches.is_empty() || self.divider(self.selected) {
            self.selected = (0..self.matches.len())
                .find(|&i| !self.divider(i))
                .unwrap_or(0);
        }
        self.show_picked();
    }
}

#[derive(Debug)]
pub(super) struct Origin {
    pane: usize,
    id: cellix_wire::state::ObjectId,
    revision: u64,
    view: super::super::DocView,
}

impl Window {
    fn quick_origin(&self, replica: &Replica) -> Option<Origin> {
        let id = self.active()?;
        Some(Origin {
            pane: self.focus,
            id,
            revision: replica.doc(id)?.head.revision,
            view: self.panes[self.focus].view(),
        })
    }

    fn restore_quick(&mut self, replica: &Replica) {
        if let Some(origin) = self.palette.preview.take()
            && let Some(pane) = self.panes.get_mut(origin.pane)
            && replica
                .doc(origin.id)
                .is_some_and(|doc| doc.head.revision == origin.revision)
        {
            pane.set_view(origin.id, origin.view);
        }
    }

    /// Remembers where a jump leaves from. A new jump forgets the way forward.
    pub(in crate::state::window) fn mark_jump(&mut self, replica: &Replica) {
        if let Some(here) = self.quick_origin(replica) {
            let left = self.palette.before_jump.last();
            if left.is_none_or(|o| (o.id, o.view.caret) != (here.id, here.view.caret)) {
                if self.palette.before_jump.len() == 100 {
                    self.palette.before_jump.remove(0);
                }
                self.palette.before_jump.push(here);
            }
        }
        self.palette.after_jump.clear();
    }

    /// Goes back to where the last jump left from, or forward again.
    pub(in crate::state::window) fn travel(&mut self, replica: &Replica, back: bool) {
        loop {
            let palette = &mut self.palette;
            let from = match back {
                true => &mut palette.before_jump,
                false => &mut palette.after_jump,
            };
            let Some(origin) = from.pop() else {
                let way = if back { "back" } else { "forward" };
                self.said = Some(format!("Nowhere to go {way} to"));
                return;
            };
            if !replica.shell.tabs.iter().any(|tab| tab.id == origin.id) {
                continue;
            }
            if let Some(here) = self.quick_origin(replica) {
                match back {
                    true => self.palette.after_jump.push(here),
                    false => self.palette.before_jump.push(here),
                }
            }
            self.pick(Some(origin.id));
            if replica
                .doc(origin.id)
                .is_some_and(|doc| doc.head.revision == origin.revision)
            {
                self.panes[self.focus].set_view(origin.id, origin.view);
            }
            return;
        }
    }

    pub(in crate::state::window) fn finish_quick_jump(&mut self, replica: &Replica) {
        let Some((id, (target, column))) = self.palette.loading else {
            return;
        };
        if self.active() != Some(id) {
            self.palette.loading = None;
            return;
        }
        if replica
            .shell
            .tabs
            .iter()
            .any(|t| t.id == id && t.incomplete)
        {
            return;
        }
        let Some(doc) = replica.doc(id).filter(|d| d.known) else {
            return;
        };
        let line = target.min(doc.head.lines.saturating_sub(1));
        let pane = &mut self.panes[self.focus];
        let at = if let Some(text) = doc.line(line) {
            self.palette.loading = None;
            column.min(text.trim_end_matches(['\r', '\n']).chars().count())
        } else {
            0
        };
        pane.place((line, at), false);
        let rows = pane.rows();
        if let Some(view) = pane.view_mut() {
            view.top = line.saturating_sub(rows / 2);
            view.top_column = 0;
        }
    }

    pub(in crate::state::window) fn preview_quick(&mut self, replica: &Replica) {
        let selected = self.palette.open.as_ref().and_then(|open| {
            let Entry::File(index) = open.current()? else {
                return None;
            };
            let list = open.files.as_ref()?.list.as_ref()?;
            if let QuickRow::Symbol { preview, .. } = list.rows[index] {
                preview
            } else {
                None
            }
        });
        let Some((line, start, end)) = selected else {
            self.restore_quick(replica);
            return;
        };
        if self.palette.preview.is_none() {
            self.palette.preview = self.quick_origin(replica);
        }
        let Some(origin) = self.palette.preview.as_ref() else {
            return;
        };
        if self.active() != Some(origin.id)
            || self.focus != origin.pane
            || replica
                .doc(origin.id)
                .is_none_or(|d| d.head.revision != origin.revision)
        {
            return;
        }
        let pane = &mut self.panes[self.focus];
        pane.place((line, start as usize), false);
        if end > start {
            pane.place((line, end as usize), true);
        }
        let rows = pane.rows();
        if let Some(view) = pane.view_mut() {
            view.top = line.saturating_sub(rows / 2);
            view.top_column = 0;
        }
    }

    pub(in crate::state::window) fn open_quick(
        &mut self,
        replica: &Replica,
        command: cellix_input::Command,
    ) -> Option<Vec<Out>> {
        if replica.minor < QUICK_SINCE {
            self.said = Some("Update the server to use Quick Open".into());
            return Some(Vec::new());
        }
        // Symbols are the file's, which a page hides. Files open in front of the page.
        if command == cellix_input::Command::GoToSymbol
            && let Some(out) = self.kept_from_file(replica, command)
        {
            return Some(out);
        }
        let mut query = TextBox::default();
        match command {
            cellix_input::Command::GoToSymbol => query.insert("@"),
            cellix_input::Command::GoToWorkspaceSymbol => query.insert("#"),
            _ => {}
        }
        self.palette.open = Some(Open {
            files: Some(Box::default()),
            query,
            ..Open::default()
        });
        Some(self.watch_quick(replica))
    }

    // Keep the entire field, including the caret, when a leading > is inserted or removed.
    pub(super) fn quick_mode(&mut self, replica: &Replica) {
        let Some(open) = self.palette.open.as_mut() else {
            return;
        };
        if open.files.is_some() && open.query.starts_with('>') {
            let query = std::mem::take(&mut open.query);
            self.open_commands(replica);
            let commands = self.palette.open.as_mut().unwrap();
            commands.quick_commands = true;
            commands.query = query;
            commands.filter();
        } else if open.quick_commands && !open.query.starts_with('>') {
            let query = std::mem::take(&mut open.query);
            *open = Open {
                files: Some(Box::default()),
                query,
                ..Open::default()
            };
        }
    }

    pub(in crate::state::window) fn watch_quick(&mut self, replica: &Replica) -> Vec<Out> {
        self.quick_mode(replica);
        let here = self.active();
        let Some(open) = self.palette.open.as_mut().filter(|o| o.files.is_some()) else {
            if std::mem::take(&mut self.palette.walking) {
                return self.act_on(replica, SHELL, Action::Quick(Quick::Close));
            }
            return Vec::new();
        };
        let row = open.current();
        let files = open.files.as_mut().unwrap();
        if files.picking.is_some() {
            return Vec::new();
        }
        let step = if files.search.is_none() {
            self.palette.walking = true;
            files.search = Some(self.serial + 1);
            Quick::Search {
                here,
                text: open.query.text().to_owned(),
                pasted: files.pasted,
            }
        } else if let Some(list) = &files.list {
            if files.enter {
                let Some(Entry::File(index)) = row else {
                    if !list.walking {
                        files.enter = false;
                    }
                    return Vec::new();
                };
                let token = match list.rows[index] {
                    QuickRow::File { token, .. }
                    | QuickRow::Line { token, .. }
                    | QuickRow::Symbol { token, .. } => token,
                    _ => return Vec::new(),
                };
                files.picking = Some(self.serial + 1);
                Quick::Pick {
                    search: list.search,
                    token,
                }
            } else if list.more
                && !list.walking
                && !files.requesting
                && open.top + 2 * usize::from(palette::ROWS) >= list.rows.len()
            {
                files.requesting = true;
                Quick::More {
                    search: list.search,
                    from: list.rows.len() as u32,
                }
            } else {
                return Vec::new();
            }
        } else {
            return Vec::new();
        };
        self.act_on(replica, SHELL, Action::Quick(step))
    }

    pub(in crate::state::window) fn quick_refused(&mut self, serial: u64) {
        if let Some(files) = self.palette.open.as_mut().and_then(|o| o.files.as_mut())
            && (files.picking == Some(serial) || files.search == Some(serial))
        {
            self.palette.close();
        }
    }

    pub(in crate::state::window) fn take_quick(
        &mut self,
        replica: &Replica,
        applied: &Applied,
    ) -> Vec<Out> {
        let mut out = Vec::new();
        let Some(open) = self.palette.open.as_mut() else {
            return out;
        };
        if let Some(list) = &applied.quick_list {
            open.show_files(list);
        }
        let Some(files) = &mut open.files else {
            return out;
        };
        if applied.snapshot {
            // Search again after resync. A pick is never replayed.
            files.changed();
            open.filter();
            return out;
        }
        if let Some((serial, id, place)) = applied.quick_picked
            && files.picking == Some(serial)
            && replica.shell.tabs.iter().any(|tab| tab.id == id)
        {
            self.restore_quick(replica);
            self.mark_jump(replica);
            self.palette.walking = false;
            self.palette.close();
            self.side.focused = false;
            self.project.panel.focus = None;
            self.project.target = None;
            self.finding = None;
            // Out from behind a page, as a file pressed in the tree comes.
            out.extend(self.leave_page(replica));
            self.pick(Some(id));
            if let Some((line, column)) = place {
                let target = (line.saturating_sub(1), column.saturating_sub(1) as usize);
                if replica
                    .shell
                    .tabs
                    .iter()
                    .any(|t| t.id == id && t.incomplete)
                {
                    self.palette.loading = Some((id, target));
                } else {
                    let pane = &mut self.panes[self.focus];
                    pane.place(target, false);
                    let rows = pane.rows();
                    if let Some(view) = pane.view_mut() {
                        view.top = target.0.saturating_sub(rows / 2);
                        view.top_column = 0;
                    }
                }
            }
        }
        out
    }
}
