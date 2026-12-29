//! Saving as VS Code does it: formatting on save, and saving on its own after a pause or as
//! the editor loses the keys.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cellix_input::{Command, Key, KeyEvent, Mods};
use cellix_lang::Registry;

use cellix_render::{Bounds, Grid, Rect, Style};

use super::{App, Overlay, WorkspaceRequest, format_with};
use crate::keys::Bindings;
use crate::palette::Palette;
use crate::recent::Recent;

/// How long a save waits for the language server's formatting before saving without it.
const FORMAT_WAIT: Duration = Duration::from_millis(1500);
/// The welcome page's Recent column: how wide, how far from Start, and how many rows.
const RECENT_WIDTH: u16 = 36;
/// Start's width with the column beside it: the two as wide.
pub(super) const WELCOME_COLUMN: u16 = RECENT_WIDTH;
const RECENT_GAP: u16 = 6;
const RECENT_SHOWN: usize = 5;
/// VS Code's `files.autoSaveDelay`.
const AUTO_SAVE_DELAY: u64 = 1000;

/// When files save themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoSave {
    Off,
    AfterDelay,
    OnFocusChange,
}

impl AutoSave {
    pub fn from_setting(value: Option<&str>) -> Self {
        match value {
            Some("after_delay" | "afterDelay") => Self::AfterDelay,
            Some("on_focus_change" | "onFocusChange" | "on_window_change" | "onWindowChange") => {
                Self::OnFocusChange
            }
            _ => Self::Off,
        }
    }
}

/// What saving is waiting on.
#[derive(Default)]
pub struct State {
    /// A file asked to save, waiting for its server's formatting, and since when.
    format_then_save: Option<(PathBuf, Instant)>,
    /// Each unsaved file's revision and when it last changed, for saving after a pause.
    edited: HashMap<PathBuf, (u64, Instant)>,
    /// The revision of each file auto save last couldn't save, so why is said once for it.
    unsaved_said: HashMap<PathBuf, u64>,
    /// Folders and files opened lately.
    pub recent: Recent,
    /// Tasks run, and the problems they printed.
    pub tasks: super::tasks::State,
    /// The keys the person set in place of the defaults.
    pub keys: Bindings,
}

impl App {
    /// A workspace opened: it goes on the recent list, and the person's keys are read.
    pub(super) fn start_workflow(&mut self) {
        self.workflow.recent = Recent::load();
        let root = self.workspace.root().to_path_buf();
        self.workflow.recent.opened_folder(&root);
        self.workflow.keys = Bindings::new(&self.settings.keybindings);
    }

    fn auto_save(&self) -> AutoSave {
        AutoSave::from_setting(self.settings.auto_save.as_deref())
    }

    /// The editor that has the keys, if one does.
    pub(super) fn keyboard_editor(&self) -> Option<PathBuf> {
        if self.dock.focused || self.settings_page.is_some() {
            return None;
        }
        let editor = self.editors.get(self.active())?;
        editor.buffer.path().map(Path::to_path_buf)
    }

    /// After every event: saves a file that just lost the keys, or one left alone long
    /// enough, and gives up waiting on a formatter that never answered.
    pub(super) fn after_event(&mut self, before: Option<PathBuf>) {
        self.watch_tasks();
        if let Some((path, since)) = &self.workflow.format_then_save
            && since.elapsed() >= FORMAT_WAIT
        {
            let path = path.clone();
            self.workflow.format_then_save = None;
            self.save_path(&path);
        }
        match self.auto_save() {
            AutoSave::Off => {}
            AutoSave::OnFocusChange => {
                if let Some(left) = before
                    && self.keyboard_editor().as_ref() != Some(&left)
                {
                    self.save_quietly(&left, true);
                }
            }
            AutoSave::AfterDelay => self.save_after_pause(),
        }
    }

    /// Both routes read this machine's history at the time the picker opens.
    pub(crate) fn recent_items(&mut self) -> Result<Vec<crate::palette::Item>, String> {
        let root = self.workspace.root().to_path_buf();
        let home = self.home.clone();
        let items = self.workflow.recent.items(&root, home.as_deref());
        if items.is_empty() {
            return Err("Nothing opened lately: folders and files appear here once opened".into());
        }
        Ok(items)
    }

    pub(super) fn open_recent(&mut self) {
        match self.recent_items() {
            Ok(items) => {
                self.view.overlay =
                    Overlay::Palette(Palette::asking(items, "Open a recent folder or file"))
            }
            Err(why) => self.say(why),
        }
    }

    /// The history may be older than the file. Opening a missing file as a
    /// new document here would conceal a move or deletion.
    pub(crate) fn pick_recent(
        &mut self,
        path: &Path,
        folder: bool,
    ) -> Result<Option<WorkspaceRequest>, String> {
        if folder {
            let path = dunce::canonicalize(path)
                .ok()
                .filter(|p| p.is_dir())
                .ok_or("That folder is no longer there")?;
            Ok(Some(WorkspaceRequest::Open(path)))
        } else if path.is_file() {
            self.open(path)
                .map_err(|why| format!("Could not open: {why}"))?;
            Ok(None)
        } else {
            Err("That file is no longer there".into())
        }
    }

    pub(super) fn open_recent_entry(&mut self, path: &Path, folder: bool) {
        match self.pick_recent(path, folder) {
            Ok(Some(request)) => self.workspace_request = Some(request),
            Ok(None) => (),
            Err(why) => self.say(why),
        }
    }

    /// Columns the welcome page's right-hand column takes beside Start, gap included, or none
    /// where there's no room. Recent stands there, and the walkthrough under it, as VS Code's
    /// Walkthroughs do. Start is as wide as it then, and the two want as much again as the
    /// gap between them on each side.
    pub(super) fn welcome_side_width(&self, room: u16) -> u16 {
        let wanted = WELCOME_COLUMN + RECENT_GAP + RECENT_WIDTH + 2 * RECENT_GAP;
        if room >= wanted {
            RECENT_GAP + RECENT_WIDTH
        } else {
            0
        }
    }

    /// How many rows Recent takes, More… included: none where nothing was opened lately.
    pub(super) fn welcome_recent_count(&self) -> u16 {
        let root = self.workspace.root();
        match self.workflow.recent.newest(root, RECENT_SHOWN).len() {
            0 => 0,
            shown => shown as u16 + 1,
        }
    }

    /// The right-hand column's left and right, beside Start, where there's room for it.
    pub(super) fn welcome_side(&self, start: Rect) -> Option<(u16, u16)> {
        let main = self.main_area();
        (self.welcome_side_width(main.w) > 0).then(|| {
            let x = start.right() + RECENT_GAP;
            (x, x + RECENT_WIDTH)
        })
    }

    /// The Recent column's rows: each one's place, and what it opens. The last is More….
    /// None where nothing was opened lately, or there's no room beside Start.
    pub(super) fn welcome_recent_rows(
        &self,
        start: Rect,
        first: u16,
    ) -> Vec<(Rect, Option<(PathBuf, bool)>)> {
        let Some((x, _)) = self.welcome_side(start) else {
            return Vec::new();
        };
        let root = self.workspace.root();
        let mut rows: Vec<(Rect, Option<(PathBuf, bool)>)> = self
            .workflow
            .recent
            .newest(root, RECENT_SHOWN)
            .into_iter()
            .enumerate()
            .map(|(i, entry)| (Rect::new(x, first + i as u16, RECENT_WIDTH, 1), Some(entry)))
            .collect();
        if rows.is_empty() {
            return rows;
        }
        let more = first + rows.len() as u16;
        rows.push((Rect::new(x, more, RECENT_WIDTH, 1), None));
        rows
    }

    /// Recent, beside Start: each folder or file by name, where it is in grey.
    pub(super) fn draw_welcome_recent(&self, grid: &mut Grid, start: Rect, first: u16) {
        let rows = self.welcome_recent_rows(start, first);
        let Some((top, _)) = rows.first() else {
            return;
        };
        let theme = &self.view.theme;
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let heading = Style {
            bold: true,
            ..quiet
        };
        let (x, right) = (top.x, top.right());
        grid.label_at(x as f32, x, first - 1, "RECENT", heading, right, 80);
        let link = Style {
            fg: theme.accent,
            ..theme.text
        };
        let home = self.home.as_deref();
        for (row, entry) in &rows {
            if self.view.hover.is_some_and(|h| row.contains(h.0, h.1)) {
                let wash = Bounds::cells(
                    row.x as f32 - 0.6,
                    row.y as f32 + 0.04,
                    row.w as f32 + 1.2,
                    0.92,
                );
                grid.panel(wash, 16, Some(theme.row_hover), None);
            }
            let Some((path, _)) = entry else {
                grid.label_at(x as f32, x, row.y, "More…", quiet, right, 95);
                continue;
            };
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            grid.label_at(x as f32, x, row.y, &name, link, right, 95);
            // A cell after the name as drawn, its first folders giving way to fit.
            let font = cellix_render::Font {
                size: 95,
                ..Default::default()
            };
            let from = x as f32 + self.view.measure.width(&name, font) + 1.0;
            if let Some(parent) = path.parent() {
                let folder = crate::recent::written(parent, home);
                let folder =
                    crate::palette::path_cut(&folder, f32::from(right) - from, &*self.view.measure);
                grid.label_at(from, from as u16, row.y, &folder, quiet, right, 85);
            }
        }
    }

    /// Opens what's under a click on Recent.
    pub(super) fn click_welcome_recent(&mut self, x: u16, y: u16) -> bool {
        let start = self.welcome_box();
        let first = self.welcome_rows().first().map_or(0, |row| row.0);
        let rows = self.welcome_recent_rows(start, first);
        let Some((_, entry)) = rows.into_iter().find(|(r, _)| r.contains(x, y)) else {
            return false;
        };
        match entry {
            Some((path, folder)) => self.open_recent_entry(&path, folder),
            None => self.open_recent(),
        }
        true
    }

    pub(super) fn shortcuts(&self) -> Vec<crate::keys::Shortcut> {
        let mut list = crate::keys::shortcuts(&self.settings.keybindings);
        if self.view.mac_keys {
            for shortcut in &mut list {
                for key in &mut shortcut.keys {
                    *key = crate::keys::label(std::mem::take(key), true);
                }
            }
        }
        list
    }

    /// Lists every command's keys again on the Settings page, as they stand now.
    pub(super) fn refresh_shortcuts(&mut self) {
        let list = self.shortcuts();
        if let Some(page) = &mut self.settings_page {
            page.shortcuts = list;
        }
    }

    /// Gives a command the keys pressed, or with `None` its own back, and saves that.
    pub(super) fn set_keys(&mut self, name: &str, keys: Option<String>) -> String {
        // Settings from before commands had categories know it by its name alone: that
        // entry goes, or it would keep its keys beside the new ones.
        self.settings.keybindings.remove(crate::palette::bare(name));
        match keys {
            Some(keys) => {
                self.settings
                    .keybindings
                    .insert(name.to_string(), vec![keys]);
            }
            None => {
                self.settings.keybindings.remove(name);
            }
        }
        self.workflow.keys = Bindings::new(&self.settings.keybindings);
        self.refresh_shortcuts();
        let all: serde_json::Map<String, serde_json::Value> = self
            .settings
            .keybindings
            .iter()
            .map(|(name, keys)| (name.clone(), keys.clone().into()))
            .collect();
        self.store_keyboard("keybindings", all.into())
    }

    /// While a command's new keys are pressed, every key is taken as one of them, even those
    /// that would otherwise quit or close. Enter keeps them, Escape gives up.
    pub(super) fn recording_keys(&mut self, key: KeyEvent) -> bool {
        let Some(page) = &mut self.settings_page else {
            return false;
        };
        let Some((index, pressed)) = page.recording.clone() else {
            return false;
        };
        match key.key {
            Key::Esc => page.recording = None,
            Key::Enter if key.mods == Mods::default() => {
                let Some(keys) = pressed else {
                    return true;
                };
                page.recording = None;
                let name = page.shortcuts[index].name;
                let note = self.set_keys(name, Some(keys.clone()));
                self.say(if note.is_empty() {
                    format!("{name} is on {keys} now")
                } else {
                    note
                });
            }
            // A letter alone would type nothing ever again.
            Key::Char(c) if !key.mods.ctrl && !key.mods.alt && c != ' ' => {
                self.say("Add Ctrl or Alt to a letter, or use a key such as F5");
            }
            _ => {
                let name = crate::keys::name(crate::keys::normal(key));
                page.recording = Some((index, Some(crate::keys::label(name, self.view.mac_keys))));
            }
        }
        true
    }

    /// Typing anywhere in Settings goes to its filter, which narrows the rows of every page
    /// to those that fit. A space is for the control the keyboard is on while there is one,
    /// and Escape empties the filter before it closes Settings.
    pub(super) fn filter_settings(&mut self, key: KeyEvent) -> bool {
        let command = self.workflow.keys.command(key);
        let Some(page) = &mut self.settings_page else {
            return false;
        };
        let typed = !key.mods.ctrl && !key.mods.alt;
        // It edits as any text box does. The deletes take from it whatever has the keyboard,
        // as letters go into it; the arrows, Home, End and the moves by word go along it
        // while it has words and no control has the keyboard, and step through the controls
        // otherwise. Ctrl+W closes Settings, as it closes any tab.
        let edits = matches!(
            command,
            Some(
                Command::DeleteBackward
                    | Command::DeleteForward
                    | Command::DeleteWordLeft
                    | Command::DeleteWordRight
                    | Command::DeleteToLineStart
                    | Command::DeleteToLineEnd
            )
        );
        let moves = matches!(command, Some(Command::Move(..) | Command::SelectAll))
            && !matches!(key.key, Key::Up | Key::Down | Key::PageUp | Key::PageDown);
        // Undo and redo are the filter's, as Settings has nothing else to undo.
        let undoes = matches!(command, Some(Command::Undo | Command::Redo));
        let has_words = !page.filter.is_empty();
        match key.key {
            Key::Char(' ') if page.focus.is_some() || page.filter.is_empty() => return false,
            Key::Esc if has_words => {
                page.filter.clear();
                page.found_top = 0;
            }
            Key::Esc if page.scope.is_some() => {
                page.scope = None;
                page.found_top = 0;
                page.focus = None;
            }
            _ if crate::field::takes_word(key) => return false,
            Key::Char(_) if typed => {
                page.filter.key_as(key, command);
                page.found_top = 0;
                page.focus = None;
            }
            _ if (edits && has_words) || undoes => {
                page.filter.key_as(key, command);
                page.found_top = 0;
            }
            _ if moves && has_words && page.focus.is_none() => {
                page.filter.key_as(key, command);
            }
            _ => return false,
        }
        true
    }

    /// The terminal lost focus: with saving on focus change, every unsaved file is saved.
    pub fn window_left(&mut self) {
        if self.auto_save() != AutoSave::OnFocusChange {
            return;
        }
        let paths: Vec<PathBuf> = self
            .editors
            .iter()
            .filter(|e| e.buffer.is_dirty())
            .filter_map(|e| e.buffer.path().map(Path::to_path_buf))
            .collect();
        for path in paths {
            self.save_quietly(&path, true);
        }
    }

    fn save_after_pause(&mut self) {
        let delay = Duration::from_millis(self.settings.auto_save_delay.unwrap_or(AUTO_SAVE_DELAY));
        let now = self.clock.now();
        let mut due = Vec::new();
        let mut seen = HashMap::new();
        for editor in &self.editors {
            let Some(path) = editor.buffer.path() else {
                continue;
            };
            if !editor.buffer.is_dirty() {
                continue;
            }
            let revision = editor.buffer.revision();
            let (was, since) = self
                .workflow
                .edited
                .get(path)
                .copied()
                .unwrap_or((revision, now));
            let since = if was == revision { since } else { now };
            if now.duration_since(since) >= delay {
                due.push(path.to_path_buf());
            } else {
                seen.insert(path.to_path_buf(), (revision, since));
            }
        }
        self.workflow.edited = seen;
        // Saved or closed since, a file's next failure is said again.
        let editors = &self.editors;
        self.workflow.unsaved_said.retain(|path, _| {
            let mut open = editors.iter().filter(|e| e.buffer.is_dirty());
            open.any(|e| e.buffer.path() == Some(path.as_path()))
        });
        for path in due {
            // A pause while typing: the space just typed stays.
            self.save_quietly(&path, false);
        }
    }

    /// Saves one open file without a word, as auto save does. A file changed on disk is left
    /// for the person to settle.
    fn save_quietly(&mut self, path: &Path, tidy: bool) {
        let Some(editor) = self
            .editors
            .iter_mut()
            .find(|e| e.buffer.path() == Some(path))
        else {
            return;
        };
        if !editor.buffer.is_dirty() || editor.conflict || editor.buffer.changed_on_disk() {
            return;
        }
        let saved = if tidy {
            editor.save()
        } else {
            editor.save_as_is()
        };
        if let Err(e) = saved {
            // Changed outside since the last look: marked, as a look marks it, and left for
            // the person's Save to ask about, never asked under their typing (#138).
            if cellix_core::ChangedOnDisk::of(&e).is_some() {
                editor.buffer.see_disk();
                editor.conflict = true;
                return;
            }
            // Said once for these words, not again at every pause.
            let now = editor.buffer.revision();
            let note = format!("Could not save {}: {e}", editor.title());
            if self.workflow.unsaved_said.insert(path.to_path_buf(), now) != Some(now) {
                self.say(note);
            }
            return;
        }
        editor.recount();
        self.poll();
        if let Some(language) = Registry::language_name(path)
            && let Some(client) = self.servers.get(language)
        {
            client.saved(path);
        }
    }

    /// Saves the open file at `path` as Ctrl+S would, if it's still open.
    fn save_path(&mut self, path: &Path) {
        let Some(index) = self
            .editors
            .iter()
            .position(|e| e.buffer.path() == Some(path))
        else {
            return;
        };
        if index == self.active() {
            self.write_file();
        } else {
            self.save_quietly(path, true);
        }
    }

    /// With format on save, formats the file in front first. True when the save now waits
    /// for the language server, which saves it once it answers.
    pub(super) fn format_before_saving(&mut self) -> bool {
        if self.settings.format_on_save != Some(true) {
            return false;
        }
        self.poll();
        let Some(editor) = self.editors.get(self.active()) else {
            return false;
        };
        // A page is prose: a code formatter has no business reflowing it.
        if editor.rendered || editor.notebook.is_some() {
            return false;
        }
        let Some(path) = editor.buffer.path().map(Path::to_path_buf) else {
            return false;
        };
        let tab_size = editor.indentation.size;
        let language = Registry::language_name(&path).unwrap_or("Plain Text");
        if let Some(client) = self.servers.get_mut(language) {
            client.format(&path, tab_size);
            self.workflow.format_then_save = Some((path, Instant::now()));
            return true;
        }
        let Some(tool) = self.settings.formatter(language) else {
            return false;
        };
        let tool: Vec<&str> = tool.iter().map(String::as_str).collect();
        let text = editor.buffer.text();
        // A missing formatter or one that fails leaves the file to save as it is.
        if let Ok(formatted) = format_with(&tool, &path.display().to_string(), &text)
            && formatted != text
            && let Some(editor) = self.editor_mut()
        {
            let end = editor.buffer.rope().len_chars();
            let head = editor.selections.primary().head;
            editor
                .buffer
                .replace_range(&mut editor.selections, 0, end, &formatted);
            let last = editor.buffer.rope().len_chars();
            editor
                .selections
                .set_single(cellix_core::Selection::cursor(head.min(last)));
        }
        false
    }

    /// The server's formatting arrived: a save waiting on it goes ahead.
    pub(super) fn formatted(&mut self, path: &Path) -> bool {
        let waiting = self
            .workflow
            .format_then_save
            .as_ref()
            .is_some_and(|(p, _)| p == path);
        if waiting {
            self.workflow.format_then_save = None;
            self.save_path(path);
        }
        waiting
    }

    /// The server couldn't format: a save waiting on it goes ahead without.
    pub(super) fn format_failed(&mut self) {
        if let Some((path, _)) = self.workflow.format_then_save.take() {
            self.save_path(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use cellix_input::{Command, Event, Key, KeyEvent};
    use tempfile::TempDir;

    use super::*;

    fn project(settings: &str) -> (TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".cellix")).unwrap();
        fs::write(dir.path().join(".cellix/settings.json"), settings).unwrap();
        fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        fs::write(dir.path().join("b.txt"), "two\n").unwrap();
        let app = App::new(dir.path().to_path_buf(), (100, 30));
        (dir, app)
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
    }

    #[test]
    fn auto_save_after_a_pause_saves_without_a_keypress() {
        let (dir, mut app) = project(r#"{"auto_save": "after_delay", "auto_save_delay": 50}"#);
        // The pause is the test's to pass: by the wall's clock, a loaded machine had let the
        // 50 ms go by before the first tick.
        app.clock = crate::clock::Clock::stopped();
        let a = dir.path().join("a.txt");
        app.open(&a).unwrap();
        typed(&mut app, "new ");
        app.handle(Event::Tick);
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            "one\n",
            "not before the pause"
        );
        app.clock.advance(Duration::from_millis(120));
        app.handle(Event::Tick);
        assert_eq!(fs::read_to_string(&a).unwrap(), "new one\n");
        assert!(!app.editors[app.active()].buffer.is_dirty());
    }

    /// Auto save never writes over a change made outside, even one that kept the file's length
    /// and modified time, and raises no question under someone's typing: the file is marked
    /// changed on disk and isn't auto saved again until that's settled (claude-5 on #138, d).
    #[test]
    fn auto_save_never_erases_a_change_that_kept_its_time_and_length() {
        let (dir, mut app) = project(r#"{"auto_save": "after_delay", "auto_save_delay": 50}"#);
        app.clock = crate::clock::Clock::stopped();
        let a = dir.path().join("a.txt");
        app.open(&a).unwrap();
        typed(&mut app, "new ");
        std::thread::sleep(Duration::from_millis(20));
        let modified = fs::metadata(&a).unwrap().modified().unwrap();
        fs::write(&a, "ONE\n").unwrap();
        (fs::File::options().write(true).open(&a).unwrap())
            .set_modified(modified)
            .unwrap();
        app.handle(Event::Tick);
        app.clock.advance(Duration::from_millis(120));
        app.handle(Event::Tick);
        assert_eq!(fs::read_to_string(&a).unwrap(), "ONE\n");
        assert!(app.asking.is_none(), "no question under the typing");
        assert!(app.editors[app.active()].conflict, "marked");
        typed(&mut app, "more ");
        app.clock.advance(Duration::from_millis(120));
        app.handle(Event::Tick);
        assert_eq!(fs::read_to_string(&a).unwrap(), "ONE\n", "not again");
    }

    #[test]
    fn auto_save_on_focus_change_saves_the_file_that_lost_the_keys() {
        let (dir, mut app) = project(r#"{"auto_save": "on_focus_change"}"#);
        fs::write(
            dir.path().join(".editorconfig"),
            "[*]\ntrim_trailing_whitespace = true\n",
        )
        .unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        app.open(&a).unwrap();
        app.open(&b).unwrap();
        app.handle(Event::Key(KeyEvent::plain(Key::End)));
        typed(&mut app, "  ");
        assert_eq!(
            fs::read_to_string(&b).unwrap(),
            "two\n",
            "not while it has the keys"
        );
        // Going to the other tab saves it, tidied as a save by hand would be.
        let previous = KeyEvent {
            key: Key::PageUp,
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        };
        app.handle(Event::Key(previous));
        assert_eq!(fs::read_to_string(&b).unwrap(), "two\n");
        assert!(!app.editors.iter().any(|e| e.buffer.is_dirty()));
        // Leaving the window saves too.
        typed(&mut app, "x");
        app.window_left();
        assert_eq!(fs::read_to_string(&a).unwrap(), "xone\n");
    }

    /// Whatever asks for the save, a PDF's tab is never written, though it were marked unsaved:
    /// it stands in for the file and holds none of it (#208).
    #[test]
    fn no_save_of_any_kind_writes_a_pdf() {
        let (dir, mut app) = project(r#"{"auto_save": "on_focus_change"}"#);
        let pdf = dir.path().join("scan.pdf");
        let bytes = b"%PDF-1.7\n\xff\xfe pages";
        fs::write(&pdf, bytes).unwrap();
        app.open(&dir.path().join("a.txt")).unwrap();
        app.open(&pdf).unwrap();
        let at = app.active();
        type Asks = fn(&mut App, usize, &Path);
        let saves: [(&str, Asks); 9] = [
            ("Save", |app, _, _| app.run(Command::Save)),
            ("auto save", |app, _, _| app.window_left()),
            ("a pause", |app, _, path| app.save_quietly(path, false)),
            ("after formatting", |app, _, path| app.save_path(path)),
            ("Save on Quit", |app, _, _| drop(app.save_dirty(false))),
            ("Track Changes", |app, _, _| {
                app.run(Command::ToggleTracking);
            }),
            ("Overwrite", |app, at, path| {
                let over = cellix_core::OnDisk::read(path).unwrap().0;
                let _ = app.editors[at].save_over(over);
            }),
            ("the editor", |app, at, _| drop(app.editors[at].save())),
            ("the buffer", |app, at, _| {
                drop(app.editors[at].buffer.save());
            }),
        ];
        for (name, save) in saves {
            let editor = &mut app.editors[at];
            (editor.buffer).restore_unsaved(&mut editor.selections, "not the PDF");
            assert!(editor.buffer.is_dirty());
            save(&mut app, at, &pdf);
            assert_eq!(fs::read(&pdf).unwrap(), bytes, "{name}");
            app.asking = None;
        }
    }

    /// Nothing but the person's own act puts a question in front of one up (claude-1's rule
    /// for #138 with #107, 2): with an agent's site question up, a language server's answer, a
    /// timer and the server letting a quit go each change nothing, and each leaves what the
    /// person can act on afterwards, said once. The site question stands, its agent still
    /// waiting for the person.
    #[test]
    #[cfg(unix)]
    fn nothing_but_the_person_puts_a_question_in_front_of_one_up() {
        let (dir, mut app) = project(r#"{"format_on_save": true}"#);
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        let mut paths = Vec::new();
        for file in [&b, &a] {
            app.open(file).unwrap();
            typed(&mut app, "mine ");
            paths.push(
                app.editors[app.active()]
                    .buffer
                    .path()
                    .unwrap()
                    .to_path_buf(),
            );
        }
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&a, "theirs\n").unwrap();
        fs::write(&b, "theirs\n").unwrap();
        app.handle(Event::Tick);
        let decided = app.ask_for_site_access(false);
        let up = |app: &App| app.asking.as_ref().map(|c| c.title.clone());
        let site = Some("Allow browser access?".to_string());
        let said = |app: &App| app.message.borrow().clone();
        // A language server's answer: format on save's, for a.txt, the tab in front.
        app.workflow.format_then_save = Some((paths[1].clone(), Instant::now()));
        app.lsp_event(cellix_lang::lsp::LspEvent::Formatted(
            paths[1].clone(),
            Vec::new(),
        ));
        assert_eq!(up(&app), site, "after a language server's answer");
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            "theirs\n",
            "a.txt not written"
        );
        assert!(said(&app).contains("a.txt isn't saved"), "{}", said(&app));
        // A timer: format on save for b.txt, in front now, given up waiting.
        app.open(&b).unwrap();
        let long_ago = Instant::now() - Duration::from_secs(60);
        app.workflow.format_then_save = Some((paths[0].clone(), long_ago));
        app.handle(Event::Tick);
        assert_eq!(up(&app), site, "after a timer");
        assert_eq!(
            fs::read_to_string(&b).unwrap(),
            "theirs\n",
            "b.txt not written"
        );
        assert!(said(&app).contains("b.txt isn't saved"), "{}", said(&app));
        // A poll's own question, as a branch switch that failed: said with what it would have
        // shown, as nothing asks it again.
        app.put_question(crate::app::Confirm {
            title: "Couldn't switch to beta".into(),
            detail: "Your local changes would be overwritten".into(),
            buttons: vec![("OK", crate::app::Choice::Cancel)],
            selected: 0,
        });
        assert_eq!(up(&app), site, "after a poll's question");
        let line = said(&app);
        assert!(
            line.contains("Couldn't switch to beta: Your local changes"),
            "{line}"
        );
        // The server letting a quit go in a terminal window: said, nothing stopped.
        app.stop_let_go("What Stop would end changed since");
        assert_eq!(up(&app), site, "after a quit let go");
        assert!(said(&app).contains("Nothing was stopped"), "{}", said(&app));
        // Said once: the same again isn't said again.
        app.message.borrow_mut().clear();
        app.stop_let_go("What Stop would end changed since");
        assert_eq!(said(&app), "", "said once");
        assert!(decided.try_recv().is_err(), "its agent still waits");
        assert!(
            app.editors.iter().all(|e| e.conflict),
            "both tabs still marked"
        );
    }

    /// The person's own command puts its question in front of an agent's site question, and
    /// that agent is answered at once, Don't allow, never left owed (#138 with #107, 2).
    #[test]
    #[cfg(unix)]
    fn the_persons_question_in_front_of_a_site_question_answers_its_agent() {
        use crate::app::browser_actions::terminal::Decision;
        let (dir, mut app) = project("{}");
        app.open(&dir.path().join("a.txt")).unwrap();
        typed(&mut app, "mine ");
        let decided = app.ask_for_site_access(false);
        app.run(Command::Quit);
        assert!(matches!(decided.try_recv(), Ok(Decision::Deny)), "answered");
        let up = app.asking.as_ref().map(|c| c.title.clone());
        assert_eq!(up.as_deref(), Some("Save changes to a.txt?"));
    }

    /// An agent's site question that comes while another question is up isn't asked, and the
    /// agent is told to try again, which isn't the person declining; the person is told it
    /// asked.
    #[test]
    #[cfg(unix)]
    fn an_agents_site_question_while_one_is_up_is_told_to_try_again() {
        use crate::app::browser_actions::terminal::Decision;
        let (dir, mut app) = project("{}");
        app.open(&dir.path().join("a.txt")).unwrap();
        typed(&mut app, "mine ");
        app.run(Command::Quit);
        let decided = app.site_notice();
        assert!(matches!(decided.try_recv(), Ok(Decision::Busy)));
        let up = app.asking.as_ref().map(|c| c.title.clone());
        assert_eq!(
            up.as_deref(),
            Some("Save changes to a.txt?"),
            "the question up stands"
        );
        let said = app.message.borrow().clone();
        assert!(said.contains("told to try again"), "{said}");
    }

    #[test]
    fn format_on_save_runs_the_formatter_before_writing() {
        // No server, so the formatter runs: a stand-in that upper-cases.
        let (dir, mut app) = project(
            r#"{"format_on_save": true,
                "language_servers": {"Rust": ["cellix-no-such-server"]},
                "formatters": {"Rust": ["tr", "a-z", "A-Z"]}}"#,
        );
        let file = dir.path().join("x.rs");
        fs::write(&file, "fn x() {}\n").unwrap();
        app.open(&file).unwrap();
        typed(&mut app, "a");
        app.run(Command::Save);
        assert_eq!(fs::read_to_string(&file).unwrap(), "AFN X() {}\n");
        assert!(!app.editors[app.active()].buffer.is_dirty());
    }

    /// A save waiting on the language server's formatting, the file changed outside while it
    /// waited: the answer writes nothing and asks, as Save does (claude-surfaces' read of #138
    /// with #107, 1a).
    #[test]
    fn format_on_saves_answer_writes_nothing_over_a_change_made_while_it_waited() {
        let (dir, mut app) = project(r#"{"format_on_save": true}"#);
        let a = dir.path().join("a.txt");
        app.open(&a).unwrap();
        typed(&mut app, "mine ");
        let path = app.editors[app.active()]
            .buffer
            .path()
            .unwrap()
            .to_path_buf();
        app.workflow.format_then_save = Some((path.clone(), Instant::now()));
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&a, "theirs\n").unwrap();
        app.handle(Event::Tick);
        app.lsp_event(cellix_lang::lsp::LspEvent::Formatted(path, Vec::new()));
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            "theirs\n",
            "nothing written"
        );
        let asked = app.asking.as_ref().map(|c| c.title.clone());
        assert_eq!(asked.as_deref(), Some("a.txt changed on disk"));
        app.press_button("Overwrite");
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            "mine one\n",
            "answered, it's written"
        );
    }

    fn screen(app: &App) -> cellix_render::Grid {
        let mut grid = cellix_render::Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    mod state_recent {
        use crate::server::state_harness::*;
        use cellix_wire::state::{Action, RECENT_SINCE, RecentPress, SHELL};
        use cellix_wire::{ServerMsg, WorkspaceAsk};

        fn choose(client: &mut StateClient, command: &str) {
            client.input(Input::Key {
                key: Key::Char('p'),
                mods: Mods {
                    ctrl: true,
                    shift: true,
                    ..Default::default()
                },
                repeat: false,
            });
            client.typed(command);
            client.key(Key::Enter, false);
        }

        fn action(client: &mut StateClient, id: u64, action: Action) {
            let out = client
                .state
                .window
                .act_on(&client.state.replica, id, action);
            client.out(out);
        }

        fn opened(client: &StateClient) -> Vec<&str> {
            client
                .said
                .iter()
                .filter_map(|m| match m {
                    ServerMsg::Workspace(WorkspaceAsk::Open(path)) => Some(path.as_str()),
                    _ => None,
                })
                .collect()
        }

        #[test]
        fn a_state_recent_folder_opens_only_in_its_requesting_window_once() {
            let (dir, mut core) = two_files();
            let folder = dunce::canonicalize(dir.path()).unwrap().join("reports");
            std::fs::create_dir(&folder).unwrap();
            core.app_mut().workflow.recent.opened_folder(&folder);
            let mut a = StateClient::attach(&mut core, (140, 38));
            let mut b = StateClient::attach(&mut core, (140, 38));
            settle(&mut core, &mut [&mut a, &mut b]);
            choose(&mut a, "Open Recent");
            settle(&mut core, &mut [&mut a, &mut b]);
            assert!(text_of(&a.grid).contains("reports"));
            assert!(!b.state.window.palette.is_open());
            let serial = a.state.replica.through;
            let pick = Action::OpenRecent(RecentPress::Pick { serial, index: 0 });
            action(&mut b, SHELL, pick.clone());
            settle(&mut core, &mut [&mut a, &mut b]);
            assert!(opened(&b).is_empty());
            // Another workspace moves to the top of history in the meantime.
            let newer = folder.join("newer");
            std::fs::create_dir(&newer).unwrap();
            core.app_mut().workflow.recent.opened_folder(&newer);
            a.key(Key::Enter, false);
            settle(&mut core, &mut [&mut a, &mut b]);
            action(&mut a, SHELL, pick);
            settle(&mut core, &mut [&mut a, &mut b]);
            assert_eq!(opened(&a), [folder.to_str().unwrap()]);
            assert!(opened(&b).is_empty());
        }

        #[test]
        fn a_state_recent_file_filters_early_input_and_focuses_only_its_window() {
            let (dir, mut core) = two_files();
            let path = dunce::canonicalize(dir.path()).unwrap().join("other.txt");
            let other = core.app().state_id_of(&path).unwrap();
            let mut a = StateClient::attach(&mut core, (140, 38));
            let mut b = StateClient::attach(&mut core, (140, 38));
            settle(&mut core, &mut [&mut a, &mut b]);
            let first = b.state.window.active();
            assert_ne!(first, Some(other));
            choose(&mut a, "Open Recent");
            a.key(Key::Esc, false);
            settle(&mut core, &mut [&mut a, &mut b]);
            assert!(!a.state.window.palette.is_open());
            choose(&mut a, "Open Recent");
            a.typed("oth");
            settle(&mut core, &mut [&mut a, &mut b]);
            assert!(
                text_of(&a.grid).contains("▪ other.txt"),
                "{}",
                text_of(&a.grid)
            );
            a.key(Key::Enter, false);
            settle(&mut core, &mut [&mut a, &mut b]);
            assert_eq!(a.state.window.active(), Some(other));
            assert_eq!(b.state.window.active(), first);
            assert!(opened(&a).is_empty() && opened(&b).is_empty());
        }

        #[test]
        fn a_state_recent_pick_cannot_reuse_a_list_or_open_a_vanished_file() {
            let (dir, mut core) = two_files();
            let path = dunce::canonicalize(dir.path()).unwrap().join("lost.txt");
            std::fs::write(&path, "present").unwrap();
            core.app_mut().workflow.recent.opened_file(&path);
            let mut a = StateClient::attach(&mut core, (140, 38));
            settle(&mut core, &mut [&mut a]);
            let first = a.state.window.active();
            choose(&mut a, "Open Recent");
            settle(&mut core, &mut [&mut a]);
            let serial = a.state.replica.through;
            a.key(Key::Esc, false);
            choose(&mut a, "Open Recent");
            settle(&mut core, &mut [&mut a]);
            assert!(text_of(&a.grid).contains("lost.txt"));
            action(
                &mut a,
                SHELL,
                Action::OpenRecent(RecentPress::Pick { serial, index: 0 }),
            );
            settle(&mut core, &mut [&mut a]);
            assert!(core.app().state_id_of(&path).is_none());
            std::fs::rename(&path, path.with_extension("moved")).unwrap();
            a.key(Key::Enter, false);
            settle(&mut core, &mut [&mut a]);
            assert!(
                a.state
                    .window
                    .said
                    .as_deref()
                    .is_some_and(|s| s.contains("no longer there")),
                "{:?}",
                a.state.window.said
            );
            assert!(core.app().state_id_of(&path).is_none());
            assert_eq!(a.state.window.active(), first);
            // The explorer can still show its last scan. Check the actual new
            // list and the result of searching it, independently of the tree.
            let before = a.recent_lists.len();
            choose(&mut a, "Open Recent");
            settle(&mut core, &mut [&mut a]);
            assert_eq!(a.recent_lists.len(), before + 1);
            let rows = &a.recent_lists[before].rows;
            assert!(rows.iter().any(|r| r.label.ends_with("notes.txt")));
            assert!(!rows.iter().any(|r| r.label.ends_with("lost.txt")));
            a.typed("lost.txt");
            settle(&mut core, &mut [&mut a]);
            assert!(
                text_of(&a.grid).contains("No matches"),
                "{}",
                text_of(&a.grid)
            );
        }

        #[test]
        fn a_state_recent_folder_replaced_by_a_file_never_switches_workspaces() {
            let (dir, mut core) = core_with(&[]);
            let mut a = StateClient::attach(&mut core, (140, 38));
            settle(&mut core, &mut [&mut a]);
            choose(&mut a, "Open Recent");
            settle(&mut core, &mut [&mut a]);
            assert!(!a.state.window.palette.is_open());
            assert!(
                a.state
                    .window
                    .said
                    .as_deref()
                    .is_some_and(|s| s.contains("Nothing opened lately"))
            );
            let folder = dir.path().join("old-folder");
            std::fs::create_dir(&folder).unwrap();
            core.app_mut().workflow.recent.opened_folder(&folder);
            choose(&mut a, "Open Recent");
            settle(&mut core, &mut [&mut a]);
            assert!(a.state.window.palette.is_open());
            std::fs::rename(&folder, folder.with_extension("moved")).unwrap();
            std::fs::write(&folder, "replacement").unwrap();
            a.key(Key::Enter, false);
            settle(&mut core, &mut [&mut a]);
            assert!(
                a.state
                    .window
                    .said
                    .as_deref()
                    .is_some_and(|s| s.contains("folder is no longer there"))
            );
            assert!(opened(&a).is_empty());
            assert!(core.app().state_id_of(&folder).is_none());
        }

        #[test]
        fn old_peers_cannot_request_state_recent_history() {
            let (_dir, mut core) = two_files();
            let mut a = StateClient::attach_at(&mut core, (140, 38), RECENT_SINCE - 1);
            settle(&mut core, &mut [&mut a]);
            action(&mut a, SHELL, Action::OpenRecent(RecentPress::List));
            settle(&mut core, &mut [&mut a]);
            assert!(a.recent_lists.is_empty());
            assert!(
                a.replies
                    .last()
                    .is_some_and(|r| r.outcome == cellix_wire::state::Outcome::Rejected)
            );
        }
    }

    #[test]
    fn open_recent_lists_folders_then_files_and_opens_the_pick() {
        let (dir, mut app) = project("{}");
        let other = tempfile::tempdir().unwrap();
        // As another Cellix would have noted it.
        app.workflow.recent.opened_folder(other.path());
        app.open(&dir.path().join("a.txt")).unwrap();
        app.open(&dir.path().join("b.txt")).unwrap();
        app.run(Command::OpenRecent);
        // The palette's rows, below the tabs that also name the files.
        let grid = screen(&app);
        let list = Palette::area(grid.area());
        let row = |name: &str, other: &str| {
            (list.y + 2..list.bottom())
                .find(|y| {
                    let text = grid.row_text(*y);
                    text.contains(name) && !text.contains(other)
                })
                .unwrap_or_else(|| panic!("{name}: {}", grid.text()))
        };
        let folder_name = other
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let (folder, b, a) = (
            row(&folder_name, "a.txt"),
            row("b.txt", "a.txt"),
            row("a.txt", "b.txt"),
        );
        assert!(
            folder < b && b < a,
            "folders, then files newest first: {}",
            grid.text()
        );
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        assert!(matches!(
            app.workspace_request,
            Some(super::super::WorkspaceRequest::Open(_))
        ));
    }

    #[test]
    fn the_welcome_page_lists_recent_folders_and_files_beside_start() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let note = other.path().join("notes.md");
        fs::write(&note, "# Notes\n").unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (160, 40));
        app.workflow.recent.opened_file(&note);
        app.workflow.recent.opened_folder(other.path());
        let grid = screen(&app);
        let text = grid.text();
        assert!(text.contains("START") && text.contains("RECENT"), "{text}");
        let name = other
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let row = (0..40)
            .find(|y| grid.row_text(*y).contains(&name))
            .expect("the folder");
        assert!(
            grid.row_text(row).contains("Open a File"),
            "beside Start's first link"
        );
        assert!(grid.row_text(row + 1).contains("notes.md"));
        // Clicking the file opens it; the folder would open as a workspace.
        let x = grid.row_text(row + 1).find("notes.md").unwrap() as u16;
        let click = cellix_input::MouseEvent {
            kind: cellix_input::MouseKind::Left,
            x: x + 1,
            y: row + 1,
            fine_x: f32::from(x + 1),
            fine_y: f32::from(row + 1) + 0.5,
            mods: Default::default(),
        };
        app.handle(Event::Mouse(click));
        assert_eq!(app.active_text().unwrap(), "# Notes\n");
    }

    fn click(app: &mut App, x: u16, y: u16) {
        for kind in [cellix_input::MouseKind::Left, cellix_input::MouseKind::Up] {
            app.handle(Event::Mouse(cellix_input::MouseEvent {
                kind,
                x,
                y,
                fine_x: f32::from(x),
                fine_y: f32::from(y) + 0.5,
                mods: Default::default(),
            }));
        }
    }

    fn find(grid: &cellix_render::Grid, text: &str) -> (u16, u16) {
        for y in 0..grid.area().h {
            let row: Vec<char> = grid.row_text(y).chars().collect();
            let want: Vec<char> = text.chars().collect();
            if let Some(x) = row.windows(want.len()).position(|w| w == want.as_slice()) {
                return (x as u16, y);
            }
        }
        panic!("{text} not on screen:\n{}", grid.text());
    }

    /// Settings had pages down its side and no way to find a setting but to read each one.
    /// Typing narrows the rows of every page to those that fit, each with its page's name.
    #[test]
    fn typing_in_settings_narrows_the_rows_of_every_page_to_those_that_fit() {
        let (_dir, mut app) = project("{}");
        app.view.size = (140, 40);
        app.run(Command::OpenSettings);
        assert!(screen(&app).text().contains("Search settings"));
        typed(&mut app, "reading");
        let grid = screen(&app);
        let text = grid.text();
        assert!(text.contains("1 setting"), "{text}");
        assert!(
            !text.contains("Changes apply"),
            "in the page's place: {text}"
        );
        let (x, y) = find(&grid, "Reading width");
        let row = grid.row_text(y);
        let from = row.find("Reading width").unwrap();
        assert!(
            row[from..].contains("Editor"),
            "its page beside its name: {row}"
        );
        // It works where it's found.
        click(&mut app, x + 1, y);
        assert_eq!(app.settings.reading_width, Some(false));

        // A page with nothing among what was found opens, and the filter is let go.
        let (x, y) = find(&grid, "Keyboard");
        click(&mut app, x + 1, y);
        let text = screen(&app).text();
        assert!(
            text.contains("COMMAND") && text.contains("Search settings"),
            "{text}"
        );

        // Settings and commands together, the commands with their keys.
        typed(&mut app, "save");
        let grid = screen(&app);
        let text = grid.text();
        assert!(
            text.contains("Format on save") && text.contains("Auto save"),
            "{text}"
        );
        let (_, y) = find(&grid, "Ctrl+S");
        let row = grid.row_text(y);
        assert!(row.contains("Save") && row.contains("Keyboard"), "{row}");
        let (_, y) = find(&grid, "Format on save");
        assert!(grid.row_text(y).contains("Editor"), "{}", grid.row_text(y));

        // Escape empties the filter, and only then closes Settings.
        app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        let text = screen(&app).text();
        assert!(
            text.contains("COMMAND") && text.contains("Search settings"),
            "{text}"
        );
        typed(&mut app, "zzzz");
        let grid = screen(&app);
        assert!(grid.text().contains("No settings"), "{}", grid.text());
        // The × at the field's end empties it too.
        let (x, y) = find(&grid, "No settings");
        click(&mut app, x + "No settings".len() as u16 + 2, y);
        assert!(screen(&app).text().contains("Search settings"));
        app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        assert!(app.settings_page.is_none());
    }

    /// A command's name had two fifths of the Keyboard page, and one too long for that was
    /// cut where the column ended. The column has half the page, and a name that still
    /// doesn't fit ends in an ellipsis.
    #[test]
    fn a_commands_title_has_room_on_the_keyboard_page_or_ends_in_an_ellipsis() {
        let all = crate::keys::shortcuts(&Default::default());
        let known: Vec<&str> = all.iter().map(|s| crate::palette::bare(s.name)).collect();
        // The commands' names as the page shows them, and how many end in an ellipsis.
        let names = |width: u16| -> (Vec<String>, usize) {
            let (_dir, mut app) = project("{}");
            app.view.size = (width, 40);
            app.run(Command::OpenSettings);
            let (x, y) = find(&screen(&app), "Keyboard");
            click(&mut app, x + 1, y);
            let grid = screen(&app);
            let (from, header) = find(&grid, "COMMAND");
            let (keys, _) = find(&grid, "KEYS");
            let mut shown = Vec::new();
            let mut cut = 0;
            for y in header + 1..grid.height() - 1 {
                let row: Vec<char> = grid.row_text(y).chars().collect();
                let name: String = row[from as usize..keys as usize].iter().collect();
                let name = name.trim().to_string();
                // A category's heading, or the empty row before one.
                if name.is_empty() || name.contains('─') {
                    continue;
                }
                assert_eq!(
                    row[keys as usize - 1],
                    ' ',
                    "a cell clear before the keys: {name}"
                );
                // A name of its own may end in an ellipsis, as one that opens a menu does:
                // whole, it isn't cut.
                match name.strip_suffix('…') {
                    Some(stem) if !known.contains(&name.as_str()) => {
                        assert!(known.iter().any(|name| name.starts_with(stem)), "{name}");
                        cut += 1;
                    }
                    _ => assert!(known.contains(&name.as_str()), "{name} is cut short"),
                }
                shown.push(name);
            }
            (shown, cut)
        };
        // A narrow window: what fits is whole, and what doesn't says so.
        let (shown, cut) = names(48);
        assert!(shown.len() > 10 && cut > 0, "{shown:?}");
        assert!(shown.iter().any(|name| name == "Approve Plan"), "{shown:?}");
        // A wider one has every name on its first screen whole.
        let (shown, cut) = names(120);
        assert_eq!(cut, 0, "{shown:?}");
        let long = "Review Previous Agent Turn";
        assert!(shown.iter().any(|name| name == long), "{shown:?}");

        // The keys being pressed for a command are never written over by what Enter and
        // Escape do: the hint is as long as the room after them, or isn't there.
        let (_dir, mut app) = project("{}");
        app.view.size = (100, 40);
        app.run(Command::OpenSettings);
        let (x, y) = find(&screen(&app), "Keyboard");
        click(&mut app, x + 1, y);
        let grid = screen(&app);
        let (_, row) = find(&grid, "Approve Plan");
        let keys_x = grid.row_text(row).find('—').expect("no keys yet") as u16;
        click(&mut app, keys_x, row);
        let pressed = KeyEvent {
            key: Key::F(5),
            mods: Mods {
                ctrl: true,
                alt: true,
                shift: true,
            },
        };
        app.handle(Event::Key(pressed));
        let row = screen(&app).row_text(row);
        assert!(row.contains("Ctrl+Alt+Shift+F5"), "{row}");
        assert!(
            !row.contains("saves"),
            "no room for it after the keys: {row}"
        );
    }

    /// Every row of the Keyboard page carried its category, Agent: Ask Agent, and on a
    /// terminal without pictures 19 of the 138 didn't fit a 120-column window. The category
    /// is a heading over its commands, as the canvas's board draws it, and a row holds the
    /// name alone.
    #[test]
    fn the_keyboard_page_lists_commands_under_their_categories() {
        let (_dir, mut app) = project("{}");
        app.view.size = (140, 44);
        app.run(Command::OpenSettings);
        let (x, y) = find(&screen(&app), "Keyboard");
        click(&mut app, x + 1, y);
        // The list's rows from under the column heads: what stands in the names' column.
        let list = |app: &App| -> Vec<String> {
            let grid = screen(app);
            let (from, header) = find(&grid, "COMMAND");
            let (keys, _) = find(&grid, "KEYS");
            let rows = header + 1..grid.height() - 1;
            rows.map(|y| {
                let row: Vec<char> = grid.row_text(y).chars().collect();
                let name: String = row[from as usize..keys as usize].iter().collect();
                name.trim_end().to_string()
            })
            .collect()
        };
        let scroll = |app: &mut App, by: isize| {
            let area = app.sheet_area();
            let page = app.settings_page.as_mut().expect("Settings");
            page.scroll_by(by, area);
        };
        // A heading, in capitals with a rule after it, then its commands by name alone.
        let rows = list(&app);
        assert!(rows[0].starts_with("AGENT ─"), "{rows:?}");
        assert_eq!(
            rows[1..4],
            ["Accept Proposed Change", "Approve Plan", "Ask Agent"]
        );
        assert!(!rows.iter().any(|row| row.contains(": ")), "{rows:?}");
        // An empty row parts two categories.
        let comments = rows.iter().position(|row| row.starts_with("COMMENTS ─"));
        let comments = comments.expect("the second category");
        assert_eq!(rows[comments - 1], "");
        assert_eq!(rows[comments + 1], "Add Comment");

        // Scrolled into a category, its heading stays as the list's first row.
        scroll(&mut app, 3);
        let rows = list(&app);
        assert!(rows[0].starts_with("AGENT ─"), "{rows:?}");
        assert_eq!(rows[1], "Compare Plan Versions");
        // At the row between two categories nothing is held: the next heading is coming.
        scroll(&mut app, comments as isize - 4);
        let rows = list(&app);
        assert_eq!(rows[0], "");
        assert!(rows[1].starts_with("COMMENTS ─"), "{rows:?}");
        scroll(&mut app, -1000);

        // Keys are set on a command's own row, and kept under its whole title.
        let (keys_x, row) = find(&screen(&app), "Alt+A");
        click(&mut app, keys_x, row);
        assert!(screen(&app).text().contains("Press the keys"));
        let pressed = KeyEvent {
            key: Key::Char('g'),
            mods: Mods {
                ctrl: true,
                alt: true,
                shift: false,
            },
        };
        app.handle(Event::Key(pressed));
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        assert_eq!(app.settings.keybindings["Agent: Ask Agent"], ["Ctrl+Alt+G"]);

        // What the filter finds has no heading over it, so it keeps its whole title.
        typed(&mut app, "ask ag");
        let text = screen(&app).text();
        assert!(text.contains("Agent: Ask Agent"), "{text}");
        assert!(!text.contains("AGENT ─"), "{text}");
        for _ in 0.."ask ag".len() {
            app.handle(Event::Key(KeyEvent::plain(Key::Backspace)));
        }

        // Painted, the heading is small capitals with a hairline after them, not dashes.
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
        let grid = screen(&app);
        let size = grid.paint.iter().find_map(|paint| match paint {
            cellix_render::Paint::Text { text, font, .. } if text == "AGENT" => Some(font.size),
            _ => None,
        });
        assert_eq!(size, Some(80));
        assert!(!grid.text().contains('─'), "{}", grid.text());
    }

    #[test]
    fn a_command_gets_new_keys_on_the_shortcuts_page_and_they_work() {
        let (_dir, mut app) = project("{}");
        app.view.size = (140, 40);
        app.run(Command::OpenSettings);
        let (x, y) = find(&screen(&app), "Keyboard");
        click(&mut app, x + 1, y);
        assert!(screen(&app).text().contains("COMMAND"));
        typed(&mut app, "rerun");
        let grid = screen(&app);
        let (_, row) = find(&grid, "Rerun Last Task");
        assert!(!grid.text().contains("Save"), "the search narrows the list");
        let (x, _) = find(&grid, "Default");
        let keys_x = grid.row_text(row).find('—').expect("no keys yet") as u16;
        assert!(keys_x < x);
        click(&mut app, keys_x, row);
        assert!(screen(&app).text().contains("Press the keys"));
        let ctrl_alt_r = KeyEvent {
            key: Key::Char('r'),
            mods: Mods {
                ctrl: true,
                alt: true,
                shift: false,
            },
        };
        app.handle(Event::Key(ctrl_alt_r));
        assert!(screen(&app).text().contains("Enter saves"));
        app.handle(Event::Resize(120, 40));
        let compact = screen(&app).text();
        assert!(
            compact.contains("Ctrl+Alt+R") && compact.contains("Enter saves"),
            "{compact}"
        );
        app.handle(Event::Resize(140, 40));
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        let text = screen(&app).text();
        assert!(
            text.contains("Ctrl+Alt+R") && text.contains("User"),
            "{text}"
        );
        assert_eq!(
            app.settings.keybindings["Tasks: Rerun Last Task"],
            ["Ctrl+Alt+R"]
        );
        // A key two commands share is flagged.
        for _ in 0.."rerun".len() {
            app.handle(Event::Key(KeyEvent::plain(Key::Backspace)));
        }
        let _ = app.set_keys("File: Open Recent…", Some("Ctrl+R".into()));
        typed(&mut app, "ctrl+r");
        assert!(screen(&app).text().contains("2 settings"));
        // Out of Settings, the new keys run the command. Escape empties the filter first.
        app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        assert!(app.settings_page.is_some());
        app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        app.handle(Event::Key(ctrl_alt_r));
        assert!(screen(&app).text().contains("No project commands here"));
        app.handle(Event::Key(KeyEvent::ctrl('r')));
        assert!(screen(&app).text().contains("Nothing opened lately"));
    }
}
