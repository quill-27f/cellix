//! One-line questions in state windows. Review Remote Doc and Go to Line share
//! the palette's field. Ctrl+L asks for a line in the box a frame
//! window asks in, at the palette's place (`palette::prompt_bar`, `prompt_label`,
//! `prompt_field`), and Enter puts the caret at the start of the line typed, counting from
//! one, as the frame route's `Editor::go_to_line` does. It has every key and press while
//! it's asked; Esc, or a press outside it, puts it away.

use cellix_input::{Key as InputKey, KeyEvent};
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::state::LanguageAsk;
use cellix_wire::{Input, MouseKind};

use super::{Out, Window};
#[derive(Clone, Copy, Debug)]
pub(super) enum Prompt {
    Commit(u64),
    Stash(u64, cellix_wire::source::Keep),
    /// The same from the palette, whatever Source Control shows.
    GitStash(cellix_wire::source::Keep),
    Line,
    Remote,
    /// The name of a new document.
    Document,
    /// The name of a new branch.
    Branch,
    /// A new name for the task shown.
    Task,
    /// The name of a new file in the Explorer's folder, of a folder there, or a new name.
    /// Words to find in every turn of the chat this page is of.
    Turns(u64),
    NewFile,
    NewFolder,
    RenameFile,
    /// The path of a file on the person's own computer, to bring here.
    Receive,
    /// The name of a program's tab.
    Tab(cellix_wire::state::ObjectId),
    /// A comment on this line of Review's.
    LineNote(u32),
    /// The file a review is saved as.
    Review,
    /// A new name for the symbol at the caret.
    Symbol,
    /// The address a page's words are to link to.
    Link,
    /// The path of a picture for a page.
    Image,
    /// The name of a layout to save.
    Layout(layout_form::Form),
}
use crate::state::replica::Replica;
use crate::{layout_form, palette};

/// What it asks, as the frame route's prompt does.
pub const ASKED: &str = "Go to line";

impl Window {
    /// Takes a key, typed text or a press while Go to Line is asked.
    pub(super) fn prompt_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let keys: Vec<KeyEvent> = match input {
            Input::Key { key, mods, .. } => vec![cellix_wire::key_event(*key, *mods)],
            Input::Text(text) => (text.chars())
                .filter_map(|c| match c {
                    '\n' | '\r' => Some(KeyEvent::plain(InputKey::Enter)),
                    c if c.is_control() => None,
                    c => Some(KeyEvent::plain(InputKey::Char(c))),
                })
                .collect(),
            Input::Mouse { kind, x, y, .. } => {
                return self.prompt_press(replica, *kind, (*x, *y), measure);
            }
        };
        for key in keys {
            let Some((prompt, field)) = &mut self.prompt else {
                break;
            };
            match key.key {
                InputKey::Esc => self.prompt = None,
                InputKey::Enter => {
                    let typed = field.text().trim().to_string();
                    let action = *prompt;
                    self.prompt = None;
                    match action {
                        Prompt::Commit(offer) => {
                            if typed.is_empty() {
                                return vec![];
                            }
                            self.source.review_draft = typed.clone();
                            let out = self.act_on(
                                replica,
                                cellix_wire::state::SHELL,
                                cellix_wire::state::Action::ReviewCommit {
                                    offer,
                                    message: typed,
                                },
                            );
                            self.source.review_commit = Some(self.serial);
                            return out;
                        }
                        Prompt::Stash(revision, kind) => {
                            return self.send_source(
                                revision,
                                cellix_wire::source::Press::Stash {
                                    kind,
                                    message: typed,
                                },
                            );
                        }
                        Prompt::GitStash(keep) => {
                            let message = typed;
                            let press = cellix_wire::git::Press::Stash { keep, message };
                            let action = cellix_wire::state::Action::Git(press);
                            return self.act_on(replica, cellix_wire::state::SHELL, action);
                        }
                        Prompt::Line => {
                            if !self.go_to_page(&typed) {
                                self.go_to_line(replica, &typed);
                            }
                        }
                        Prompt::Layout(form) => return self.save_layout(replica, typed, form),
                        Prompt::Link | Prompt::Image if typed.is_empty() => {}
                        Prompt::Image => {
                            let picture = crate::document::Insert::Image(typed);
                            return self.page_insert(replica, picture);
                        }
                        Prompt::Link => return self.page_link(replica, &typed),
                        Prompt::Document => return self.new_document(replica, typed),
                        Prompt::Task => return self.rename_task(replica, typed),
                        Prompt::NewFile
                        | Prompt::NewFolder
                        | Prompt::RenameFile
                        | Prompt::Receive => {
                            return self.name_entry(replica, action, typed);
                        }
                        Prompt::Tab(id) => {
                            let press = cellix_wire::names::Press::Tab(typed);
                            let action = cellix_wire::state::Action::Name(press);
                            return self.act_on(replica, id, action);
                        }
                        Prompt::LineNote(_) => return self.send_line_note(replica, typed),
                        Prompt::Review => {
                            let press = cellix_wire::names::Press::SaveReview(typed);
                            let action = cellix_wire::state::Action::Name(press);
                            return self.act_on(replica, cellix_wire::state::SHELL, action);
                        }
                        Prompt::Turns(id) => {
                            let press = cellix_wire::turns::Press::Find(typed);
                            return self.act_on(
                                replica,
                                id,
                                cellix_wire::state::Action::Turns(press),
                            );
                        }
                        Prompt::Symbol if typed.is_empty() => {}
                        Prompt::Symbol => {
                            return self.ask_language(replica, LanguageAsk::Rename(typed));
                        }
                        Prompt::Branch if typed.is_empty() => {}
                        Prompt::Branch => {
                            let press = cellix_wire::branches::Press::New(typed);
                            let action = cellix_wire::state::Action::Branches(press);
                            return self.act_on(replica, cellix_wire::state::SHELL, action);
                        }
                        Prompt::Remote => {
                            return self
                                .remote_press(replica, cellix_wire::remote::Press::Read(typed));
                        }
                    }
                }
                _ => {
                    field.key(key);
                }
            }
        }
        Vec::new()
    }

    /// A press on the field puts its caret there; one outside the box puts it away.
    fn prompt_press(
        &mut self,
        replica: &Replica,
        kind: MouseKind,
        (x, y): (f32, f32),
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if kind != MouseKind::Left {
            return Vec::new();
        }
        let (area, line) = self.prompt_place(self.palette_screen(measure));
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        if !area.contains(at.0, at.1) {
            self.prompt = None;
            return Vec::new();
        }
        if let Some((Prompt::Layout(form), field)) = &mut self.prompt {
            match layout_form::press(area, at) {
                Some(layout_form::Press::Start) => form.start = !form.start,
                Some(layout_form::Press::Default) => form.default = !form.default,
                Some(layout_form::Press::Save) => {
                    let (name, form) = (field.text().trim().to_string(), *form);
                    self.prompt = None;
                    return self.save_layout(replica, name, form);
                }
                Some(layout_form::Press::Cancel) => {
                    self.prompt = None;
                    return Vec::new();
                }
                None => {}
            }
        }
        if let Some((_, field)) = &mut self.prompt
            && line.contains(at.0, at.1)
        {
            let shown = Self::prompt_field_view(field, self.theme.popup);
            let place = palette::input_press(line, &shown, x, measure);
            field.set_caret(place);
        }
        Vec::new()
    }

    /// The question's box and its field's line, over `screen`.
    fn prompt_place(&self, screen: Rect) -> (Rect, Rect) {
        let place = palette::prompt_area(screen);
        match &self.prompt {
            Some((Prompt::Layout(_), _)) => layout_form::place(place, self.size.1),
            _ => place,
        }
    }

    /// The caret to the start of line `typed`, counting from one, the last where it's past
    /// the end, and into view; nothing for what isn't a number.
    fn go_to_line(&mut self, replica: &Replica, typed: &str) {
        let Ok(number) = typed.parse::<u32>() else {
            return;
        };
        let Some(id) = self.file() else {
            return;
        };
        self.mark_jump(replica);
        let pane = self.focus;
        let mut line = number.saturating_sub(1);
        // One whose length isn't here yet takes the line as typed: the pane keeps the caret
        // inside the file once it comes (`Pane::clamp`).
        if let Some(doc) = self.shown(replica, id).filter(|d| d.known) {
            line = line.min(doc.head.lines.saturating_sub(1));
        }
        self.panes[pane].place((line, 0), false);
        self.panes[pane].show_caret();
    }

    fn prompt_field_view(
        field: &crate::field::TextBox,
        behind: cellix_render::Rgb,
    ) -> palette::Input<'_> {
        palette::Input::of(field, "", true, behind)
    }

    /// Draws the question, while it's asked, at the palette's place over `screen`.
    pub(super) fn draw_prompt(
        &self,
        replica: &Replica,
        grid: &mut Grid,
        screen: Rect,
        measure: &dyn Measure,
    ) {
        let Some((prompt, field)) = &self.prompt else {
            return;
        };
        let theme = &self.theme;
        let (area, line) = self.prompt_place(screen);
        let numbered;
        let label = match prompt {
            Prompt::LineNote(line) => {
                numbered = format!("Comment on line {line}");
                &numbered
            }
            Prompt::Layout(form) => {
                let shown = Self::prompt_field_view(field, theme.popup);
                let sessions = Self::layout_sessions(replica);
                let look = (measure, theme);
                layout_form::draw(grid, (area, line), *form, &sessions, &shown, look);
                return;
            }
            Prompt::Commit(_) => "Commit message",
            Prompt::Stash(..) | Prompt::GitStash(_) => "Stash message (optional)",
            Prompt::Line => self.preview_prompt().unwrap_or(ASKED),
            Prompt::Link => "Link address",
            Prompt::Image => "Image file",
            Prompt::Branch => "New branch",
            Prompt::Task => "Name this task",
            Prompt::Symbol => "Rename to",
            Prompt::NewFile => "New file",
            Prompt::NewFolder => "New folder",
            Prompt::RenameFile => "Rename",
            Prompt::Receive => "Local file to receive",
            Prompt::Tab(_) => "Rename tab",
            Prompt::Review => "Save review as",
            Prompt::Turns(_) => "Find in every turn",
            Prompt::Document => "New document, such as notes.md",
            Prompt::Remote if area.w >= 41 => "Link to the doc  ·  Enter to continue",
            Prompt::Remote => "Link to the doc",
        };
        let shown = Self::prompt_field_view(field, theme.popup);
        palette::quick_prompt(grid, area, line, label, shown, (measure, theme));
    }
}
