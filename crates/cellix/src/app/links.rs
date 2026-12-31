//! A right click on a link, wherever Cellix shows one the person can click, opens a menu at the
//! pointer: Open Link, which does what a click (or Ctrl+click, where a click is something
//! else's) does, and Copy Link, which puts its address on the clipboard the way every copy goes,
//! by OSC 52 through the terminal, so it reaches the person's clipboard over SSH and inside tmux
//! too. The address is what the link goes to, a Markdown link's target and not its words. A
//! link to a file, as a `file:line` in a terminal's output, has Open File and Copy Path instead,
//! and a picture's name on a comment's card Open Picture and Copy Path. Where a right click
//! already opens a menu, as on a page, the link's two rows stand at its top, over a rule.
//! A link's menu drops from under the pointer's row, at its column, so the link it's about
//! stays in view: from the pointer's own row it covered all of the address but its start.
//!
//! The places: a comment's words and its replies in the Comments pane; a page's text, rendered
//! or as source, in any file (transcripts are pages); a terminal's output in the side pane, and
//! in peek.

use super::*;
use cellix_components::links::PageLink;

/// What a link goes to.
pub(super) enum Linked {
    /// A web address, or anything else a browser opens.
    Web(String),
    /// A file, at a line where the link names one.
    File(PathBuf, Option<usize>),
    /// A picture a comment names, by the name it's given there.
    Picture(String),
    /// Another comment, by its number: "#33", "comment 33".
    Comment(u32),
    /// A citation's entry, or a label, in a paper: its file, the line counting from one, the
    /// key, and whether it's a label rather than a citation.
    Reference(PathBuf, usize, String, bool),
}

impl App {
    /// The two rows a link's menu starts with.
    pub(super) fn link_items(&self, linked: Linked) -> Vec<MenuItem> {
        match linked {
            Linked::Web(address) => cellix_components::page_menu::link(
                false,
                MenuAction::OpenLink(address.clone()),
                MenuAction::CopyLink(address),
            ),
            Linked::File(path, line) => cellix_components::page_menu::link(
                true,
                MenuAction::OpenFile(path.clone(), line),
                MenuAction::CopyPath(path),
            ),
            Linked::Picture(name) => {
                let path = self.comment_picture_path(&name);
                vec![
                    MenuItem::new("Open Picture", MenuAction::OpenFile(path.clone(), None)),
                    MenuItem::new("Copy Path", MenuAction::CopyPath(path)),
                ]
            }
            Linked::Comment(id) => vec![MenuItem::new(
                format!("Go to Comment #{id}"),
                MenuAction::ShowComment(id),
            )],
            Linked::Reference(path, line, key, label) => vec![
                MenuItem::new(
                    if label {
                        "Go to Label"
                    } else {
                        "Go to Reference"
                    }
                    .to_string(),
                    MenuAction::OpenFile(path.clone(), Some(line)),
                ),
                MenuItem::new("Copy Key", MenuAction::CopyLink(key)),
            ],
        }
    }

    /// A link's menu, dropping from under the row at `(x, y)`, the pointer's. Over a card, as
    /// a comment's or peek's, it's every menu's colour, its line and shadow setting it off.
    pub(super) fn show_link_menu(&mut self, (x, y): (u16, u16), items: Vec<MenuItem>) {
        self.show_menu((x, y + 1), items);
    }

    /// A menu that already had `rest` starts with the link's two rows, a rule between.
    pub(super) fn with_link(&self, linked: Linked, rest: Vec<MenuItem>) -> Vec<MenuItem> {
        cellix_components::page_menu::before(self.link_items(linked), rest)
    }

    /// Goes where a link goes, as a click on it does.
    pub(super) fn open_linked(&mut self, linked: Linked) {
        match linked {
            Linked::Web(address) => self.open_page(address),
            Linked::File(path, line) => self.open_file_at(&path, line),
            Linked::Picture(name) => self.open_comment_picture(&name),
            Linked::Comment(id) => self.go_to_comment(id),
            // A citation or label is a jump like Go to Line: Go Back returns to the words.
            Linked::Reference(path, line, _, _) => {
                self.mark_jump();
                self.open_file_at(&path, Some(line));
            }
        }
    }

    /// Goes to the comment a mention names, as a press on a line's ◆ does: the Comments pane
    /// on its card, lit and in view, and its words in the file. One resolved is listed with the
    /// resolved ones, and one not here says so.
    pub(super) fn go_to_comment(&mut self, id: u32) {
        let Some(thread) = self.threads.iter().find(|t| t.id == id) else {
            self.say(format!("There's no comment #{id} in this project"));
            return;
        };
        let resolved = thread.resolved;
        // A kind listed alone would hide it.
        if self.comment_kind.is_some_and(|kind| kind != thread.kind) {
            self.comment_kind = None;
        }
        if resolved {
            self.show_resolved = true;
        }
        self.show_thread(id);
        if resolved {
            self.say(format!("Comment #{id} is resolved. Reopen brings it back"));
        }
    }

    /// Puts the cursor of the file in front on `line`, counting from one.
    pub fn go_to_line_in_front(&mut self, line: usize) {
        let area = self.focused_area();
        if let Some(editor) = self.editor_mut() {
            editor.go_to_line(line, area);
        }
    }

    /// Opens a file at a line, counting from one, and takes the keys to it.
    pub(super) fn open_file_at(&mut self, path: &Path, line: Option<usize>) {
        if let Err(e) = self.open(path) {
            self.say(format!("Could not open {}: {e}", self.relative(path)));
            return;
        }
        let area = self.focused_area();
        if let (Some(line), Some(editor)) = (line, self.editor_mut()) {
            editor.go_to_line(line, area);
        }
        self.dock.focused = false;
    }

    /// The `index`th link of comment `id`, counting through its words and then its replies, as
    /// its card shows them: a web address, or the name of a picture that can't stand on it.
    pub(super) fn comment_linked(&self, id: u32, index: usize) -> Option<Linked> {
        let view = self.comments_view();
        let thread = self.threads.iter().find(|t| t.id == id)?;
        let link = threads::links(thread, view).into_iter().nth(index)?;
        Some(if let Some(id) = threads::comment_ref(&link) {
            Linked::Comment(id)
        } else if link.contains("://") {
            Linked::Web(link)
        } else {
            Linked::Picture(link)
        })
    }

    /// A right click in the Comments pane: on a card, Copy where words on the cards are
    /// selected, Copy Comment and Copy Quote; on a link, the link's rows over those (the user,
    /// 20 November: "I cannot do copy paste from comments, which is a crucial feature").
    pub(super) fn comment_link_menu(&mut self, screen: Rect, at: (f32, u16, f32)) {
        let top = self.dock.tops.of(Front::Comments);
        let (hit, card) = self.card_rows(|shown, measure| {
            let hit = threads::hit(screen, shown, top, at, measure);
            (hit, threads::card_at(screen, shown, top, at.1, measure))
        });
        let mut items = Vec::new();
        if self.card_selected_text().is_some() {
            items.push(MenuItem::run("Copy", Command::Copy));
        }
        if let Some(thread) = card.and_then(|id| self.threads.iter().find(|t| t.id == id)) {
            let words = thread.text.clone();
            items.push(MenuItem::new(
                "Copy Comment",
                MenuAction::CopyWords(words, "Copied the comment"),
            ));
            // What it's about, as its agent is told it.
            let about = if thread.selection.is_empty() {
                &thread.quote
            } else {
                &thread.selection
            };
            if !about.trim().is_empty() {
                items.push(MenuItem::new(
                    "Copy Quote",
                    MenuAction::CopyWords(about.clone(), "Copied the words it's about"),
                ));
            }
            // The author's way to track the fix in the shared list, linked to the comment.
            let id = thread.id;
            items.push(MenuItem::new(
                "Make a To-do",
                MenuAction::Card(ThreadHit::MakeTodo(id)),
            ));
        }
        let linked = match hit {
            Some(ThreadHit::Link(id, index)) => self.comment_linked(id, index),
            _ => None,
        };
        let items = match linked {
            Some(linked) if items.is_empty() => self.link_items(linked),
            Some(linked) => self.with_link(linked, items),
            None => items,
        };
        if !items.is_empty() {
            self.show_link_menu((at.0 as u16, at.1), items);
        }
    }

    /// What a link in session `index`'s text at `spot` goes to: a web address, or a file of
    /// the project its output names, as Ctrl+click opens them.
    pub(super) fn session_linked(&self, index: usize, spot: (u16, u16)) -> Option<Linked> {
        let session = self.dock.sessions.get(index)?;
        if let Some(address) = session.link_at(spot) {
            return Some(Linked::Web(address));
        }
        if let Some(id) = session.comment_at(spot) {
            return Some(Linked::Comment(id));
        }
        let (path, line) = self.session_file(index, spot)?;
        Some(Linked::File(path, line))
    }

    /// The file session `index`'s output names at `spot`, and the line where it names one,
    /// when that file is there: read from the folder its program is in now, then from the one
    /// it started in, as an agent in a worktree names its files from there, then from the
    /// project's. Asked afresh each time, so a file an agent wrote a moment ago is found.
    pub(super) fn session_file(
        &self,
        index: usize,
        spot: (u16, u16),
    ) -> Option<(PathBuf, Option<usize>)> {
        let session = self.dock.sessions.get(index)?;
        let (file, line) = session.path_at(spot)?;
        let found = (session.folders().iter())
            .find_map(|folder| self.file_named_from(&file, folder))
            .or_else(|| self.file_named(&file))?;
        Some((found.0, line))
    }

    /// A right click on a terminal's text at `at`, its place in it being `spot`: on a link,
    /// its menu. Returns whether it was on one; elsewhere the click is what it was before.
    pub(super) fn session_link_menu(
        &mut self,
        index: usize,
        spot: (u16, u16),
        at: (u16, u16),
    ) -> bool {
        let Some(linked) = self.session_linked(index, spot) else {
            return false;
        };
        let items = self.link_items(linked);
        self.show_link_menu(at, items);
        true
    }

    /// Whether the pointer takes the hand where it is: over a link a Ctrl+press opens, with
    /// Ctrl held, since a plain press there does something else; or over a link on a comment's
    /// card, which a plain press opens. What the hand promises is what the press does.
    pub(super) fn link_look(&self, at: (u16, u16)) -> bool {
        let (x, y) = at;
        // The peek card stands over the pane, its terminal's links its own.
        if self.peek.is_some() && self.peek_link_at(at) {
            return true;
        }
        if self.dock_area().is_some_and(|a| a.contains(x, y)) {
            if self.dock.front == Front::Comments && self.comment_link_at(at) {
                return true;
            }
            return self.dock.front == Front::Session
                && self.view.ctrl
                && self.session_ctrl_link_at(at);
        }
        self.view.ctrl && self.page_ctrl_link_at(at)
    }

    /// Whether a Ctrl+press on a terminal's text at `spot` opens something: a web address, a
    /// comment a mention names, a file its output names that is there, or the name of another
    /// agent. Any other word is no link, however much it looks like a path.
    pub(super) fn session_ctrl_link(&self, index: usize, spot: (u16, u16)) -> bool {
        let Some(session) = self.dock.sessions.get(index) else {
            return false;
        };
        session.link_at(spot).is_some()
            || session.comment_at(spot).is_some()
            || self.session_file(index, spot).is_some()
            || session
                .word_at(spot)
                .is_some_and(|word| self.looks_at_name(&word, index))
    }

    /// Whether a Ctrl+press where the pointer is would open something in the side pane's own
    /// terminal.
    fn session_ctrl_link_at(&self, (x, y): (u16, u16)) -> bool {
        let Some(index) = self.dock.active else {
            return false;
        };
        self.session_ctrl_link(index, self.session_spot(x, y))
    }

    /// Whether a press on a comment's card here opens its link, as a plain press does.
    fn comment_link_at(&self, (x, y): (u16, u16)) -> bool {
        let Some(screen) = self.dock_panel() else {
            return false;
        };
        if !screen.contains(x, y) {
            return false;
        }
        let top = self.dock.tops.of(Front::Comments);
        let at = (self.view.pointer.0, y, self.view.pointer.1);
        self.card_rows(|shown, measure| threads::hit(screen, shown, top, at, measure))
            .is_some_and(|hit| matches!(hit, ThreadHit::Link(..)))
    }

    /// Whether a Ctrl+press on the page here opens a link: a row that links to a file, or a
    /// link in its text.
    fn page_ctrl_link_at(&self, (x, y): (u16, u16)) -> bool {
        if self.review.is_some() || self.settings_page.is_some() {
            return false;
        }
        if self.pane_at(x, y) != Some(self.view.focus) {
            return false;
        }
        let area = self.focused_area();
        let Some(editor) = self.editors.get(self.active()) else {
            return false;
        };
        let at = editor.position_at(area, self.view.pointer.0, y);
        self.editor_linked(area, y, at).is_some()
    }

    /// What a link at char `at` of the file in front goes to, the pointer being on row `y` of
    /// `area`: a page's row that links to a file, as a paper's `\input` does, or the address
    /// of a link in the text there.
    pub(super) fn editor_linked(&self, area: Rect, y: u16, at: usize) -> Option<Linked> {
        let editor = self.editors.get(self.active())?;
        if editor.rendered
            && let Some(Target::File(path)) = editor.row_target(area, y)
        {
            return Some(Linked::File(path, None));
        }
        let link = editor.page_link(at);
        if !matches!(link, None | Some(PageLink::Path(..))) {
            return self.resolve_page_link(editor, link?).ok();
        }
        if editor.dialect() == Dialect::Latex {
            let rope = editor.buffer.rope();
            let at = at.min(rope.len_chars());
            let line = rope.char_to_line(at);
            let text = rope.line(line).to_string();
            let column = at - rope.line_to_char(line);
            // A citation or label key in a paper: a press on what it prints goes to its entry or
            // its label, and Go Back (Ctrl+Alt+-) comes back to the words. The file in front is read
            // as it stands, unsaved words and all; the rest of the paper as it's saved.
            if let Some((slot, key)) = cellix_doc::latex::key_under(&text, column)
                && let Some(path) = editor.buffer.path()
            {
                let whole = editor.buffer.text();
                if let Some(line) = cellix_doc::latex::defined_at(&whole, &key, slot) {
                    let label = slot == cellix_doc::latex::Slot::Ref;
                    return Some(Linked::Reference(path.to_path_buf(), line, key, label));
                }
                let root = cellix_doc::latex::root_of(path, &whole);
                if let Some((file, line)) = cellix_doc::latex::definition(&key, &root, slot) {
                    let label = slot == cellix_doc::latex::Slot::Ref;
                    return Some(Linked::Reference(file, line, key, label));
                }
            }
        }
        self.resolve_page_link(editor, link?).ok()
    }

    /// Resolve on the machine holding the document. The document may have
    /// unsaved headings, so use its live outline, never an old copy on disk.
    pub(super) fn resolve_page_link(
        &self,
        editor: &Editor,
        link: PageLink,
    ) -> Result<Linked, String> {
        let root = self.workspace.root();
        let folder = editor.buffer.path().and_then(Path::parent).unwrap_or(root);
        let missing = |file: &str| format!("No file called {file} here");
        match link {
            PageLink::Address(address) => Ok(Linked::Web(address)),
            PageLink::Path(file, line) => {
                let (path, _) = self
                    .file_named_from(&file, folder)
                    .or_else(|| self.file_named(&file))
                    .ok_or_else(|| missing(&file))?;
                Ok(Linked::File(path, line))
            }
            PageLink::Beside(address) => {
                let (file, fragment) = address.split_once('#').unwrap_or((&address, ""));
                let number = |n: &str| n.parse::<usize>().ok().filter(|n| *n > 0);
                let mut line = fragment.strip_prefix('L').and_then(number);
                if file.is_empty() {
                    let path = editor.buffer.path().ok_or("This page has no file")?;
                    let line = line
                        .or_else(|| crate::outline::anchor(&editor.buffer.text(), fragment))
                        .ok_or("No such heading on this page")?;
                    return Ok(Linked::File(path.to_owned(), Some(line)));
                }
                let mut path = folder.join(file);
                if !path.is_file()
                    && let Some((name, n)) = file.rsplit_once(':')
                    && let Some(n) = number(n)
                {
                    path = folder.join(name);
                    line = Some(n);
                }
                if !path.is_file() {
                    return Err(missing(file));
                }
                Ok(Linked::File(path, line))
            }
        }
    }
}
