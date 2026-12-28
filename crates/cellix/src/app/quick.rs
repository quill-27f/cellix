//! Quick Open for one state connection. The workspace keeps the walk and the
//! original paths. A window sees only pages of labels and picks a row it was sent.

use super::{App, Finding, Item, Palette, RECENTLY_OPENED};
use cellix_wire::state::{Change, ObjectId, Quick, QuickList, QuickRow};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

const PAGE: usize = 128;

#[derive(Default)]
pub(crate) struct Picker(Option<Box<Search>>);

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker")
            .field("walking", &self.walking())
            .finish()
    }
}

enum Source {
    Files,
    File {
        path: Option<std::path::PathBuf>,
        epoch: Option<u64>,
    },
    Workspace {
        answers: std::sync::mpsc::Receiver<Vec<super::Symbol>>,
        items: Vec<Item>,
    },
}

struct Search {
    source: Source,
    // A replacement result may reuse an item index. Never let a click on its
    // predecessor at that index open the replacement instead.
    first_token: u32,
    here: Option<ObjectId>,
    palette: Palette,
    walk: Option<Finding>,
    serial: u64,
    due: Option<usize>,
    offered: HashMap<u32, Item>,
}

impl Search {
    fn new(app: &mut App, here: Option<ObjectId>, current: Option<usize>, text: &str) -> Self {
        let (palette, walk, source) = if let Some(typed) = text.strip_prefix('@') {
            let (palette, path) = if let Some(index) = current {
                app.file_symbol_list(index, typed)
            } else {
                let mut palette =
                    Palette::symbols(Vec::new(), '@', typed, "Go to a symbol in this file");
                palette.status = Some("Open a file to go to its symbols".into());
                (palette, None)
            };
            (palette, None, Source::File { path, epoch: None })
        } else if let Some(typed) = text.strip_prefix('#') {
            let mut palette = Palette::symbols(
                Vec::new(),
                '#',
                typed,
                "Type to search the workspace's symbols",
            );
            palette.status = Some(
                if app.servers.is_empty() {
                    "No language server running"
                } else {
                    "Searching…"
                }
                .into(),
            );
            let (send, answers) = std::sync::mpsc::channel();
            for client in app.servers.values_mut() {
                client.workspace_symbols_for(typed, send.clone());
            }
            (
                palette,
                None,
                Source::Workspace {
                    answers,
                    items: Vec::new(),
                },
            )
        } else {
            let (palette, walk) = app.start_quick(current);
            (palette, walk, Source::Files)
        };
        Self {
            source,
            palette,
            walk,
            here,
            serial: 0,
            due: None,
            offered: HashMap::new(),
            first_token: 0,
        }
    }

    fn refresh(&mut self, app: &App) {
        match &mut self.source {
            Source::Files => {
                if App::advance_quick(&mut self.walk, &mut self.palette) {
                    self.due = Some(0);
                }
            }
            Source::File { path, epoch } => {
                if *epoch != Some(app.symbol_epoch) {
                    *epoch = Some(app.symbol_epoch);
                    if let Some(path) = path
                        && let Some(symbols) = app.symbols.get(path)
                    {
                        self.first_token =
                            self.first_token.saturating_add(self.palette.len() as u32);
                        App::show_file_symbols(&mut self.palette, path, symbols);
                        self.due = Some(0);
                    }
                }
            }
            Source::Workspace { answers, items } => {
                for found in answers.try_iter() {
                    App::add_workspace_symbols(
                        app.workspace.root(),
                        &mut self.palette,
                        items,
                        found,
                    );
                    self.due = Some(0);
                }
            }
        }
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        if let Some(walk) = &self.walk {
            walk.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Picker {
    #[cfg(test)]
    pub(crate) fn file_count(&self) -> Option<usize> {
        self.0.as_ref().map(|s| s.palette.len())
    }

    pub(crate) fn walking(&self) -> bool {
        self.0.as_ref().is_some_and(|s| s.walk.is_some())
    }

    pub(crate) fn act(
        &mut self,
        app: &mut App,
        serial: u64,
        step: Quick,
    ) -> Result<Option<Change>, String> {
        let stale = "Quick Open changed. Search again";
        match step {
            Quick::Close => self.0 = None,
            Quick::Search { here, text, pasted } => {
                let current = here.and_then(|id| app.state_index(id));
                let text = if pasted {
                    app.palette_paste(&text, true)
                } else {
                    text
                };
                let keep = self.0.as_ref().is_some_and(|s| {
                    s.here == here
                        && matches!(s.source, Source::Files)
                        && !text.starts_with(['@', '#'])
                });
                if !keep {
                    self.0 = Some(Box::new(Search::new(app, here, current, &text)));
                }
                let s = self.0.as_mut().unwrap();
                s.serial = serial;
                s.offered.clear();
                if matches!(s.source, Source::Files) {
                    s.palette.query.set(text);
                    app.seek_file(&mut s.palette, current.is_some());
                    s.palette.refresh();
                }
                s.due = Some(0);
            }
            Quick::More { search, from } => {
                let s = self
                    .0
                    .as_mut()
                    .filter(|s| s.serial == search)
                    .ok_or(stale)?;
                if s.walk.is_none() && from as usize <= s.palette.quick_matches().len() {
                    s.due = Some(from as usize);
                }
            }
            Quick::Pick { search, token } => {
                let s = self
                    .0
                    .as_ref()
                    .filter(|s| s.serial == search)
                    .ok_or(stale)?;
                let item = s.offered.get(&token).ok_or(stale)?;
                let (id, place) = match item {
                    Item::File(path, _) => {
                        if !path.is_file() {
                            return Err("That file is no longer there".into());
                        }
                        app.open(path).map_err(|why| why.to_string())?;
                        let id = app
                            .state_id_of(path)
                            .ok_or("That file could not be opened as text")?;
                        (id, s.palette.place)
                    }
                    Item::Line(_, at) => (
                        s.here
                            .filter(|id| app.state_index(*id).is_some())
                            .ok_or(stale)?,
                        Some(*at),
                    ),
                    Item::Symbol(symbol) => {
                        let id = if matches!(s.source, Source::File { .. }) {
                            s.here
                                .filter(|id| {
                                    app.state_buffer(*id).and_then(|b| b.path())
                                        == Some(symbol.path.as_path())
                                })
                                .ok_or(stale)?
                        } else {
                            app.open(&symbol.path).map_err(|why| why.to_string())?;
                            app.state_id_of(&symbol.path).ok_or(stale)?
                        };
                        (
                            id,
                            Some(crate::palette::Place {
                                line: symbol.line.saturating_add(1),
                                column: Some(symbol.column.saturating_add(1)),
                            }),
                        )
                    }
                    _ => return Err(stale.into()),
                };
                let clamp = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
                let buffer = app.state_buffer(id).ok_or(stale)?;
                let place = place.map(|p| {
                    let column = p.column.unwrap_or(1);
                    if buffer.incomplete() {
                        return (clamp(p.line), clamp(column));
                    }
                    // Bound arbitrary line and column numbers to a real cursor,
                    // including a short line of non-ASCII characters.
                    let at = buffer.position(p.line.saturating_sub(1), column.saturating_sub(1));
                    let rope = buffer.rope();
                    let line = rope.char_to_line(at);
                    (clamp(line + 1), clamp(at - rope.line_to_char(line) + 1))
                });
                self.0 = None;
                return Ok(Some(Change::QuickPicked { serial, id, place }));
            }
        }
        Ok(None)
    }

    pub(crate) fn poll(&mut self, app: &App) -> Option<QuickList> {
        let s = self.0.as_mut()?;
        s.refresh(app);
        let from = s.due.take()?;
        let mut matches = s.palette.quick_matches().skip(from);
        let mut rows = Vec::new();
        for (index, item) in matches.by_ref().take(PAGE) {
            let token = s.first_token.checked_add(index as u32)?;
            let row = match item {
                Item::Gap => QuickRow::Gap,
                Item::Header(title) if title == RECENTLY_OPENED => QuickRow::Recent,
                Item::Header(_) => QuickRow::Files,
                Item::File(_, label) => QuickRow::File {
                    token,
                    label: label.clone(),
                },
                Item::Line(label, _) => QuickRow::Line {
                    token,
                    label: label.clone(),
                },
                Item::Symbol(symbol) => {
                    let preview = if matches!(s.source, Source::File { .. }) {
                        s.here
                            .and_then(|id| app.state_buffer(id))
                            .and_then(|buffer| {
                                let at = buffer.position(symbol.line, symbol.column);
                                let rope = buffer.rope();
                                let line = rope.char_to_line(at);
                                if line != symbol.line {
                                    return None;
                                }
                                let base = rope.line_to_char(line);
                                let (start, end) = buffer.word_at(at);
                                let (start, end) = if start >= base
                                    && start <= at
                                    && at < end
                                    && rope.char_to_line(end) == line
                                {
                                    (start, end)
                                } else {
                                    (at, at)
                                };
                                Some((line as u32, (start - base) as u32, (end - base) as u32))
                            })
                    } else {
                        None
                    };
                    QuickRow::Symbol {
                        token,
                        name: symbol.name.clone(),
                        kind: symbol.kind,
                        detail: symbol.detail.clone(),
                        far: s
                            .palette
                            .group_label(from + rows.len())
                            .or_else(|| (!symbol.place.is_empty()).then(|| symbol.place.clone())),
                        preview,
                    }
                }
                _ => continue,
            };
            if !item.divider() {
                s.offered.entry(token).or_insert_with(|| item.clone());
            }
            rows.push(row);
        }
        let place = s.palette.place.map(|p| match p.column {
            Some(column) => format!("line {}, column {column}", p.line),
            None => format!("line {}", p.line),
        });
        Some(QuickList {
            search: s.serial,
            from: from as u32,
            rows,
            more: matches.next().is_some(),
            walking: s.walk.is_some(),
            status: s.palette.status.clone(),
            query: s.palette.query.text().to_owned(),
            needle: s.palette.sought().into(),
            place,
        })
    }
}
