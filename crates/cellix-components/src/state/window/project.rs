//! The project panel belongs to a window. Only the server reads files.
use super::{Applied, Out, Replica, Window};
use crate::search::{Field, Hit, Search};
use cellix_core::Match;
use cellix_input::Command;
use cellix_render::Measure;
use cellix_wire::state::{Action, PROJECT_SEARCH_SINCE, ProjectQuery, SHELL};
use cellix_wire::{Input, Key, MouseKind};

#[derive(Debug)]
pub(super) struct Project {
    pub panel: Search,
    pub shown: bool,
    serial: Option<u64>,
    pub target: Option<Match>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            panel: Search::new(Default::default()),
            shown: false,
            serial: None,
            target: None,
        }
    }
}

impl Project {
    pub fn focused(&self) -> bool {
        self.shown && self.panel.focus.is_some()
    }

    pub fn refused(&mut self, serial: u64) {
        if self.serial == Some(serial) {
            self.serial = None;
            self.panel.finish(Vec::new(), false);
        }
    }
}

impl Window {
    pub(super) fn show_project(&mut self, replica: &Replica, replace: bool) -> Vec<Out> {
        self.compass.sidebar = false;
        self.source.shown = false;
        if replica.minor < PROJECT_SEARCH_SINCE {
            self.said = Some("Update the server to search the project".into());
            return Vec::new();
        }
        self.clear_carets();
        let out = self.close_find(replica);
        self.side.focused = false;
        self.outline.shown = false;
        self.agent_context.shown = false;
        self.todos.shown = false;
        self.project.shown = true;
        self.project.panel.focus = Some(if replace {
            Field::Replace
        } else {
            Field::Query
        });
        self.lay_out();
        out
    }

    /// Lists where a symbol is used where search results go, the keys staying in the file, as
    /// the frame route's `show_references`.
    pub(super) fn show_references(
        &mut self,
        word: String,
        hits: &[cellix_wire::state::ProjectMatch],
        limited: bool,
    ) {
        self.compass.sidebar = false;
        self.source.shown = false;
        self.outline.shown = false;
        self.agent_context.shown = false;
        self.todos.shown = false;
        self.project.shown = true;
        self.project.serial = None;
        self.project.panel.focus = None;
        self.project.panel.show(word, Vec::new());
        self.project.panel.finish(matches(hits), limited);
        self.tree_hidden = false;
        self.sidebar_drawer = self.needs_drawer();
        self.lay_out();
    }

    fn search_project(&mut self, replica: &Replica, all: bool) -> Vec<Out> {
        let panel = &mut self.project.panel;
        panel.begin();
        self.project.serial = None;
        if !panel.searching() {
            return Vec::new();
        }
        let query = ProjectQuery {
            text: panel.query.text().to_owned(),
            case: panel.options.case,
            whole: panel.options.whole,
            regex: panel.options.regex,
        };
        let replace = all.then(|| panel.replace.text().to_owned());
        let out = self.act_on(replica, SHELL, Action::SearchProject { query, replace });
        self.project.serial = Some(self.serial);
        out
    }

    pub(super) fn take_project(&mut self, replica: &Replica, applied: &Applied) -> Vec<Out> {
        if self.over().is_some() {
            self.project.shown = false;
        }
        if !self.project.shown || self.side.focused {
            self.project.panel.focus = None;
            self.project.target = None;
        }
        if applied.snapshot {
            self.project.target = None;
            if self.project.serial.is_some() {
                // A fresh snapshot may have lost a result, never repeat a replacement.
                return self.search_project(replica, false);
            }
        }
        if let Some(result) = &applied.project_results
            && self.project.serial == Some(result.serial)
        {
            self.project.serial = None;
            (self.project.panel).finish(matches(&result.hits), result.limited);
        }
        self.select_project_match(replica);
        Vec::new()
    }

    fn select_project_match(&mut self, replica: &Replica) {
        let Some(found) = self.project.target.take() else {
            return;
        };
        if self.opening.is_some() {
            self.project.target = Some(found);
            return;
        }
        let Some(id) = self.file() else {
            return;
        };
        if !replica
            .shell
            .tabs
            .iter()
            .any(|t| t.id == id && found.path.to_str() == Some(&t.path))
        {
            return;
        }
        let line = found.line as u32;
        let doc = replica.doc(id).filter(|d| d.known);
        if doc.is_some_and(|d| line >= d.head.lines) || self.pending() > 0 {
            self.said = Some("File changed. Search again".into());
            return;
        }
        let pane = &mut self.panes[self.focus];
        if let Some(text) = doc.and_then(|d| d.line(line)) {
            // A reference's line comes cut where it's very long.
            if !text.starts_with(&found.text) {
                self.said = Some("File changed. Search again".into());
                return;
            }
            pane.place((line, found.column), false);
            pane.place((line, found.column + found.len), true);
        } else {
            // Moving to the line puts it in the next watch.
            pane.place((line, 0), false);
            self.project.target = Some(found);
        }
        pane.show_caret();
    }

    pub(super) fn project_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if !self.project.shown || self.over().is_some() {
            return None;
        }
        let area = self.layout().tree?;
        let panel = &mut self.project.panel;
        match input {
            Input::Mouse {
                kind, x, y, steps, ..
            } => {
                let (col, row) = (*x as u16, *y as u16);
                if !area.contains(col, row) {
                    if *kind == MouseKind::Left {
                        panel.focus = None;
                    }
                    return None;
                }
                match kind {
                    MouseKind::ScrollUp | MouseKind::ScrollDown => {
                        let by = 3 * isize::from((*steps).max(1));
                        panel.scroll_by(if *kind == MouseKind::ScrollDown {
                            by
                        } else {
                            -by
                        });
                    }
                    MouseKind::Left => match panel.hit(area, col, row) {
                        Some(Hit::Field(field)) => {
                            self.side.focused = false;
                            if let Some(finding) = &mut self.finding {
                                finding.focused = false;
                            }
                            panel.press_field(area, (field, *x), measure, &self.theme);
                        }
                        Some(Hit::Switch(which)) => {
                            panel.options.flip(which);
                            return Some(self.search_project(replica, false));
                        }
                        Some(Hit::File(path)) => panel.toggle_file(path),
                        Some(Hit::Match(found)) => {
                            panel.focus = None;
                            self.side.focused = false;
                            self.mark_jump(replica);
                            let out = self.open(replica, found.path.to_string_lossy().into_owned());
                            self.project.target = Some(found);
                            self.select_project_match(replica);
                            return Some(out);
                        }
                        Some(Hit::ReplaceAll) => return Some(self.search_project(replica, true)),
                        None => {}
                    },
                    _ => {}
                }
            }
            Input::Text(text) => {
                panel.field_mut()?.insert(text);
                if panel.focus == Some(Field::Query) {
                    return Some(self.search_project(replica, false));
                }
            }
            Input::Key { key, mods, repeat } if panel.focus.is_some() => {
                let plain = !mods.alt && !mods.ctrl && !mods.cmd;
                match key {
                    Key::Esc if plain => panel.focus = None,
                    Key::Tab | Key::BackTab if plain => {
                        panel.focus = Some(if panel.focus == Some(Field::Query) {
                            Field::Replace
                        } else {
                            Field::Query
                        });
                    }
                    Key::Enter if plain && !repeat => {
                        let all = panel.focus == Some(Field::Replace);
                        return Some(self.search_project(replica, all));
                    }
                    Key::Enter if plain => {}
                    Key::Char(c) if mods.alt && !mods.ctrl && panel.options.flip_key(*c) => {
                        return Some(self.search_project(replica, false));
                    }
                    _ => {
                        let event = cellix_wire::key_event(*key, *mods);
                        let command = self.bindings.command(event);
                        let field = panel.field_mut()?;
                        if matches!(command, Some(Command::Copy | Command::Cut)) {
                            let mut out = Vec::new();
                            if let Some(selected) = field.selected() {
                                out.push(Out::Clipboard(selected.to_owned()));
                                if command == Some(Command::Cut) {
                                    field.insert("");
                                    if panel.focus == Some(Field::Query) {
                                        out.extend(self.search_project(replica, false));
                                    }
                                }
                            }
                            return Some(out);
                        }
                        let before = field.text().to_owned();
                        if !field.key_as(event, command) {
                            if !plain || matches!(key, Key::F(_)) {
                                return None;
                            }
                        } else if field.text() != before && panel.focus == Some(Field::Query) {
                            return Some(self.search_project(replica, false));
                        }
                    }
                }
            }
            Input::Key { key: Key::Esc, .. } if !self.side.focused => self.project.shown = false,
            _ => return None,
        }
        Some(Vec::new())
    }
}

fn matches(hits: &[cellix_wire::state::ProjectMatch]) -> Vec<Match> {
    (hits.iter())
        .map(|m| Match {
            path: m.path.clone().into(),
            line: m.line as usize,
            column: m.column as usize,
            len: m.len as usize,
            text: m.text.clone(),
        })
        .collect()
}
