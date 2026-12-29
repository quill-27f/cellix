//! Headings are read beside the files. Each client chooses only from
//! its own last list. Cursor motion and panel scrolling need no messages.
use super::{App, Dialect, Registry};
use crate::outline::Heading;
use cellix_wire::state::{Change, ObjectId, OutlineList, OutlineRow, SHELL};
use std::path::{Path, PathBuf};

impl App {
    pub(super) fn ask_outline_symbols(&mut self, index: usize) {
        let Some(editor) = self.editors.get(index).filter(|e| !e.has_page()) else {
            return;
        };
        let Some(path) = editor.buffer.path() else {
            return;
        };
        let revision = editor.buffer.revision();
        if self
            .symbols_asked
            .as_ref()
            .is_some_and(|(p, r)| p == path && *r == revision)
        {
            return;
        }
        if let Some(client) = Registry::language_name(path).and_then(|l| self.servers.get_mut(l)) {
            client.symbols(path);
            self.symbols_asked = Some((path.to_owned(), revision));
        }
    }

    pub(super) fn outline_rows(&self, index: usize) -> Vec<Heading> {
        let Some(editor) = self.editors.get(index) else {
            return Vec::new();
        };
        if !editor.has_page()
            && let Some(path) = editor.buffer.path()
        {
            return self
                .symbols
                .get(path)
                .into_iter()
                .flatten()
                .map(|symbol| Heading {
                    level: (symbol.depth + 1).min(6) as u8,
                    title: symbol.name.clone(),
                    line: symbol.line,
                    file: None,
                })
                .collect();
        }
        let folder = editor.buffer.path().and_then(Path::parent);
        crate::outline::with_editors(
            &editor.buffer.text(),
            editor.dialect(),
            folder,
            &self.editors,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    path: Option<PathBuf>,
    revision: u64,
    symbols: u64,
    chapters: Vec<(ObjectId, u64)>,
}

#[derive(Debug, Default)]
pub(crate) struct Subscription {
    doc: Option<ObjectId>,
    asked: Option<u64>,
    sent: Option<Stamp>,
    rows: Vec<Heading>,
    serial: u64,
}

impl Subscription {
    pub(crate) fn watch(&mut self, id: ObjectId) {
        self.doc = (id != SHELL).then_some(id);
        self.asked = None;
        self.sent = None;
        self.rows.clear();
    }

    pub(crate) fn request(&mut self, app: &mut App) {
        let Some(i) = self.doc.and_then(|id| app.state_index(id)) else {
            return;
        };
        let rev = app.editors[i].buffer.revision();
        if self.asked != Some(rev) {
            app.ask_outline_symbols(i);
            self.asked = Some(rev);
        }
    }

    pub(crate) fn change(&mut self, app: &App) -> Option<Change> {
        let id = self.doc?;
        let i = app.state_index(id)?;
        let editor = &app.editors[i];
        let stamp = Stamp {
            revision: editor.buffer.revision(),
            path: editor.buffer.path().map(Path::to_owned),
            symbols: if editor.has_page() {
                0
            } else {
                app.symbol_epoch
            },
            chapters: if editor.dialect() == Dialect::Latex {
                app.editors
                    .iter()
                    .filter(|e| e.object != id && e.dialect() == Dialect::Latex)
                    .map(|e| (e.object, e.buffer.revision()))
                    .collect()
            } else {
                Vec::new()
            },
        };
        if self.sent.as_ref() == Some(&stamp) {
            return None;
        }
        let rows = app.outline_rows(i);
        if self.sent.replace(stamp).is_some() && self.rows == rows {
            return None;
        }
        self.rows = rows;
        self.serial += 1;
        Some(Change::Outline(OutlineList {
            id,
            serial: self.serial,
            rows: self
                .rows
                .iter()
                .map(|h| OutlineRow {
                    title: h.title.clone(),
                    level: h.level,
                    line: h.file.is_none().then_some(h.line as u32),
                })
                .collect(),
        }))
    }

    pub(crate) fn pick(
        &mut self,
        app: &mut App,
        id: ObjectId,
        serial: u64,
        index: u32,
    ) -> Result<Change, String> {
        let stale = "The outline changed. Choose a heading again.";
        if self.doc != Some(id) || serial != self.serial {
            return Err(stale.into());
        }
        let row = index as usize;
        let heading = self.rows.get(row).ok_or(stale)?;
        // An included file can change on disk between drawing and pressing.
        let i = app.state_index(id).ok_or(stale)?;
        if app.outline_rows(i).get(row) != Some(heading) {
            self.sent = None;
            return Err(stale.into());
        }
        let opened = if let Some(path) = &heading.file {
            app.open(path).map_err(|why| why.to_string())?;
            app.state_id_of(path)
                .or_else(|| app.state_id_of(&path.canonicalize().ok()?))
                .ok_or(stale)?
        } else {
            id
        };
        Ok(Change::Opened {
            id: opened,
            line: Some((heading.line + 1) as u32),
        })
    }
}
