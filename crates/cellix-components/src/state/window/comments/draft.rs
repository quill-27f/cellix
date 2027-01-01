//! An unsent draft belongs to this window. A refusal, lost connection or
//! replacement of the original card must never discard the person's words.
use super::*;
use cellix_input::Command;
use cellix_wire::comments::{Card, Write};
use cellix_wire::review::threads::Remote;
use cellix_wire::state::{Outcome, Reply};
use threads::Draft;

const POSTING: &str = "It's being posted: wait a moment";
const POSTED: &str = "The doc has it as it was. Press Enter to save your words as a new reply.";

fn fixed(card: &Card, mode: Write) -> Option<&Remote> {
    let remote = match mode {
        Write::Reply => None,
        Write::Edit => card.thread.remote.as_ref(),
        Write::EditReply(n) => card.thread.replies.get(n as usize)?.remote.as_ref(),
    };
    remote.filter(|r| r.fixed())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Detached(u64),
    Recommendation(u64),
    Card(Box<Card>, Write),
    File {
        id: u64,
        revision: u64,
        from: u64,
        to: u64,
    },
    /// Output selected in a program's tab.
    Output {
        id: u64,
        output: cellix_wire::ask::Output,
    },
    /// A place on a PDF's page.
    Page {
        id: u64,
        revision: u64,
        bounds: [u32; 4],
        quote: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Writing {
    source: Source,
    pub(super) draft: Draft,
    pending: Option<(u64, String, String)>,
    stale: bool,
}

impl Writing {
    pub(super) fn original(&self) -> Option<&Card> {
        match &self.source {
            Source::Card(card, _) => Some(card),
            Source::File { .. }
            | Source::Page { .. }
            | Source::Output { .. }
            | Source::Detached(_)
            | Source::Recommendation(_) => None,
        }
    }

    pub(in crate::state::window) fn follow_source(&mut self, replica: &Replica, number: u64) {
        if !self.stale
            && let Source::Card(card, _) = &self.source
            && replica.comments.as_ref().and_then(|s| s.checks.detached) == Some(number)
        {
            self.draft.thread = None;
            self.draft.reply = None;
            self.draft.editing = false;
            self.draft.use_anchor(&card.thread);
            self.source = Source::Detached(number);
        }
        // Only the server knows whether identical replies are still the
        // originals. Never follow a replacement, a reconnect or a changed set.
        if !self.stale
            && let Source::Card(card, _) = &mut self.source
            && let Some(now) = replica
                .comments
                .as_ref()
                .and_then(|s| s.card(card.thread.id))
            && now.revision > card.revision
            && now.post_from.is_some_and(|first| first <= card.revision)
        {
            **card = now.clone();
        }
        if let Source::Page { id, revision, .. } = self.source {
            self.stale |= replica
                .preview(id)
                .is_none_or(|book| book.head.revision != revision);
        }
        if let Source::File { id, revision, .. } = self.source {
            self.stale |= replica.doc(id).is_none_or(|d| d.head.revision != revision)
                || !replica
                    .shell
                    .tabs
                    .iter()
                    .any(|t| t.id == id && t.path == self.draft.file);
        }
    }

    pub(in crate::state::window) fn detached(&self) -> bool {
        matches!(self.source, Source::Detached(_))
    }

    pub(super) fn hint(&self, shown: &Shown) -> Option<&'static str> {
        if self.pending.is_some() {
            Some("Saving…")
        } else if !self.current(shown) {
            Some(if self.original().is_none() {
                "File changed. Copy draft or press Esc."
            } else {
                "Comment changed. Copy draft or press Esc."
            })
        } else if let Source::Card(card, mode) = &self.source {
            fixed(card, *mode).map(|r| {
                if r.posting() {
                    POSTING
                } else {
                    "Already posted. Enter prepares a new reply."
                }
            })
        } else {
            None
        }
    }

    pub(super) fn suggest(&mut self, index: usize, measure: &dyn Measure) -> Option<&'static str> {
        if !measure.shows_emoji() {
            return None;
        }
        let found = threads::suggested(&self.draft, threads::View::default());
        let field = &mut self.draft.text;
        let caret = field.caret();
        if let Some((emoji, _)) = found.get(index)
            && let Some((colon, _)) = crate::emoji::open_code(field, caret)
        {
            field.replace(colon, caret, emoji);
            return Some(emoji);
        }
        None
    }

    fn current(&self, shown: &Shown) -> bool {
        !self.stale
            && !matches!(self.source, Source::Detached(number) | Source::Recommendation(number) if shown.checks.detached != Some(number))
            && self.original().is_none_or(|card| {
                shown
                    .card(card.thread.id)
                    .is_some_and(|c| c.revision == card.revision)
            })
    }

    pub(crate) fn disconnected(mut self) -> Self {
        self.stale = true;
        self.pending = None;
        self
    }
}

impl Window {
    /// Capture the document and byte offsets once. A later edit invalidates
    /// the draft, even when the new text contains exactly the same quote.
    fn comment_on_file(&self, replica: &Replica) -> Result<Writing, &'static str> {
        let id = self.file().ok_or("Open a file to add a comment")?;
        if self.preview_tab(id) {
            return self.comment_on_pdf(replica);
        }
        let file = path(self, replica).ok_or("Save the file before commenting")?;
        let wait = "Wait for the selected text before commenting";
        let doc = replica
            .doc(id)
            .filter(|d| d.known && self.pending() == 0)
            .ok_or(wait)?;
        let pane = &self.panes[self.focus];
        if !pane.additional.is_empty() {
            return Err("Choose one selection to comment on");
        }
        let (mut from, mut to) = pane.range(doc).ok_or(wait)?;
        if to - from > 1024 * 1024 {
            return Err("Choose up to 1 MiB to comment on");
        }
        let mut line = pane
            .selection()
            .map_or_else(|| pane.view().caret.0, |(start, _)| start.0);
        let mut words = doc.text(from, to).ok_or(wait)?;
        if words.trim().is_empty() {
            line = pane.view().caret.0;
            words = doc.line(line).ok_or(wait)?.to_owned();
            from = doc.line_start(line).ok_or(wait)?;
            to = from + words.len() as u64;
        }
        let draft = Draft::on_file(file, line as usize + 1, words.trim().to_owned());
        Ok(Writing {
            source: Source::File {
                id,
                revision: doc.head.revision,
                from,
                to,
            },
            draft,
            stale: false,
            pending: None,
        })
    }

    /// On what's picked on the PDF in front, or its page in view.
    fn comment_on_pdf(&self, replica: &Replica) -> Result<Writing, &'static str> {
        let picked = self.pdf_picked().or_else(|| self.pdf_page());
        let (id, revision, picked) = picked.ok_or("There's no page in view")?;
        let tab = replica.shell.tabs.iter().find(|t| t.id == id);
        let tab = tab
            .filter(|t| !t.path.is_empty())
            .ok_or("There's no page in view")?;
        let quote = if picked.quote.is_empty() {
            let name = tab.path.rsplit(['/', '\\']).next().unwrap_or(&tab.path);
            format!("Page {} of {name}", picked.page)
        } else {
            picked.quote.clone()
        };
        Ok(Writing {
            source: Source::Page {
                id,
                revision,
                bounds: picked.bounds.map(f32::to_bits),
                quote: picked.quote,
            },
            draft: Draft::on_file(tab.path.clone(), picked.page, quote),
            stale: false,
            pending: None,
        })
    }

    /// Comments on the page in view of a PDF, whole, whatever's picked on it.
    pub(in crate::state::window) fn comment_on_page(&mut self, replica: &Replica) -> Vec<Out> {
        if self.pdf_page().is_none() {
            self.said = Some("There's no page in view".into());
            return Vec::new();
        }
        self.drop_pdf_pick();
        self.add_comment(replica)
    }

    pub(in crate::state::window) fn add_comment(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < cellix_wire::comments::ADD_SINCE {
            self.said = Some("Update Cellix to add comments here".into());
            return Vec::new();
        }
        if self.comments.writing.is_some() {
            return Vec::new();
        }
        match self.comment_on_file(replica) {
            Err(why) => self.said = Some(why.into()),
            Ok(writing) => {
                self.drop_pdf_pick();
                self.write_new(writing);
            }
        }
        Vec::new()
    }

    /// Opens the field of a new comment.
    fn write_new(&mut self, writing: Writing) {
        self.show_panel(Panel::Comments);
        self.side.focused = true;
        self.comments.lit = None;
        self.comments.words = None;
        self.comments.undo_keys = false;
        self.comments.reveal = true;
        self.comments.draft_number += 1;
        self.comments.can_attach = true;
        self.comments.writing = Some(writing);
    }

    /// On output selected in a program's tab. The server finds the command that printed it
    /// and the places it names.
    pub(in crate::state::window) fn comment_on_output(
        &mut self,
        (id, tab): (u64, String),
        output: cellix_wire::ask::Output,
    ) -> Vec<Out> {
        let whole = output.text.trim();
        let first = whole.lines().next().unwrap_or_default().trim();
        let mut draft = Draft::on_file(String::new(), 0, first.to_owned());
        if whole.contains('\n') {
            draft.selection = whole.to_owned();
        }
        draft.about = Some(About::Output {
            tab,
            command: String::new(),
            places: Vec::new(),
        });
        self.write_new(Writing {
            source: Source::Output { id, output },
            draft,
            pending: None,
            stale: false,
        });
        Vec::new()
    }

    pub(in crate::state::window) fn discuss(
        &mut self,
        replica: &Replica,
        root: std::path::PathBuf,
        rec: &cellix_wire::compass::brief::Recommendation,
    ) -> Vec<Out> {
        if self.comments.writing.is_some() {
            self.said = Some("Finish your open comment first".into());
            return Vec::new();
        }
        let selection = format!("Compass recommendation {}\n{}", rec.id, rec.title);
        self.compass.sidebar = false;
        self.show_panel(Panel::Comments);
        if let Some(card) = replica.comments.as_ref().and_then(|s| {
            s.threads
                .iter()
                .find(|c| !c.thread.resolved && c.thread.selection == selection)
        }) {
            return self.begin_comment(replica, card.thread.id, card.revision, Write::Reply);
        }
        self.side.focused = true;
        self.comments.lit = None;
        self.comments.words = None;
        self.comments.undo_keys = false;
        self.comments.reveal = true;
        self.comments.draft_number += 1;
        self.comments.can_attach = true;
        let number = self.comments.draft_number;
        let mut draft = Draft::on_file(String::new(), 1, rec.title.clone());
        draft.selection = selection;
        self.comments.writing = Some(Writing {
            source: Source::Recommendation(number),
            draft,
            pending: None,
            stale: false,
        });
        vec![super::super::compass::act(
            self,
            cellix_wire::compass::Press::Discuss {
                root,
                id: rec.id.clone(),
                number,
            },
        )]
    }

    /// A comment that asks the agent about a problem, as frames start one: the server holds
    /// where it is and the code round it.
    pub(in crate::state::window) fn ask_about_problem(
        &mut self,
        replica: &Replica,
        file: &str,
        item: &cellix_wire::problems::Item,
    ) -> Vec<Out> {
        if self.comments.writing.is_some() {
            self.said = Some("Finish your open comment first".into());
            return Vec::new();
        }
        self.show_panel(Panel::Comments);
        self.side.focused = true;
        self.comments.lit = None;
        self.comments.words = None;
        self.comments.undo_keys = false;
        self.comments.reveal = true;
        self.comments.draft_number += 1;
        self.comments.can_attach = true;
        let number = self.comments.draft_number;
        let message = item.message.trim().to_owned();
        let mut draft = Draft::on_file(file.to_owned(), item.line as usize + 1, String::new());
        draft.about = Some(About::Problem { message });
        (draft.ask, draft.code) = (true, true);
        self.comments.writing = Some(Writing {
            source: Source::Recommendation(number),
            draft,
            pending: None,
            stale: false,
        });
        let press = cellix_wire::problems::Press::Ask {
            file: file.to_owned(),
            item: item.clone(),
            draft: number,
        };
        let shell = cellix_wire::state::SHELL;
        self.act_on(replica, shell, cellix_wire::state::Action::Problems(press))
    }

    pub(crate) fn begin_comment(
        &mut self,
        replica: &Replica,
        id: u32,
        revision: u64,
        mode: Write,
    ) -> Vec<Out> {
        if replica.minor < cellix_wire::comments::WRITE_SINCE {
            self.said = Some("Update Cellix to write replies here".into());
            return Vec::new();
        }
        let Some(card) = replica
            .comments
            .as_ref()
            .and_then(|s| s.card(id))
            .filter(|card| card.revision == revision)
        else {
            self.said = Some("That comment has changed. Check it again".into());
            return Vec::new();
        };
        if let Some(remote) = fixed(card, mode) {
            self.said = Some(
                if remote.posting() {
                    POSTING
                } else {
                    match mode {
                        Write::EditReply(_) => {
                            "Posted replies can't be edited. Add a reply instead."
                        }
                        _ => "Posted comments can't be edited. Add a reply instead.",
                    }
                }
                .into(),
            );
            return Vec::new();
        }
        let Some(draft) = Draft::on_card(&card.thread, mode) else {
            self.said = Some("These words can't be edited".into());
            return Vec::new();
        };
        self.side.focused = true;
        self.comments.lit = Some(id);
        self.comments.reveal = true;
        self.comments.draft_number += 1;
        self.comments.can_attach = replica.minor >= cellix_wire::comments::BROWSE_SINCE;
        self.comments.writing = Some(Writing {
            source: Source::Card(Box::new(card.clone()), mode),
            draft,
            pending: None,
            stale: false,
        });
        if replica.minor >= cellix_wire::comments::DRAFT_SINCE {
            return self.draft_action(
                id,
                revision,
                cellix_wire::comments::Press::BeginDraft(self.comments.draft_number),
            );
        }
        Vec::new()
    }

    fn draft_action(
        &mut self,
        thread: u32,
        revision: u64,
        press: cellix_wire::comments::Press,
    ) -> Vec<Out> {
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            revision,
            cellix_wire::state::Action::Comment { thread, press },
        )]
    }

    fn cancel_writing(&mut self, replica: &Replica) -> Vec<Out> {
        let held = self
            .comments
            .writing
            .as_ref()
            .is_some_and(|w| !matches!(w.source, Source::File { .. } | Source::Output { .. }));
        self.stop_writing();
        if held && replica.minor >= cellix_wire::comments::DRAFT_SINCE {
            return self.draft_action(
                0,
                0,
                cellix_wire::comments::Press::CancelDraft(self.comments.draft_number),
            );
        }
        Vec::new()
    }

    fn stop_writing(&mut self) {
        self.comments.writing = None;
        self.comments.pictures.clear_draft();
        self.comments.emoji = None;
        self.comments.reveal = false;
        self.side.focused = self.side_covers();
    }

    fn send_comment(&mut self, replica: &Replica) -> Vec<Out> {
        if self.pastes.attaching(self.comments.draft_number) {
            self.said = Some(super::super::paste::WAIT_FOR_PICTURE.into());
            return Vec::new();
        }
        let Some(writing) = self.comments.writing.as_ref() else {
            return Vec::new();
        };
        if writing.pending.is_some() {
            return Vec::new();
        }
        let Some(shown) = replica.comments.as_ref().filter(|s| writing.current(s)) else {
            self.said = Some("Comment changed. Copy your draft or press Esc to cancel".into());
            return Vec::new();
        };
        if let Source::Card(card, mode) = &writing.source
            && let Some(remote) = fixed(card, *mode)
        {
            if remote.posting() {
                self.said = Some(POSTING.into());
            } else {
                // Changing an edit to a reply requires a second, deliberate
                // press. The first leaves every typed word in the box.
                let writing = self.comments.writing.as_mut().unwrap();
                if let Source::Card(_, mode) = &mut writing.source {
                    *mode = Write::Reply;
                }
                writing.draft.editing = false;
                writing.draft.reply = None;
                writing.draft.kind.clear();
                self.comments.reveal = true;
                self.said = Some(POSTED.into());
            }
            return Vec::new();
        }
        let text = writing.draft.text.text().to_owned();
        if text.trim().is_empty() {
            self.said = Some("Enter some text or press Esc to cancel".into());
            return Vec::new();
        }
        let out = match &writing.source {
            Source::Detached(number) | Source::Recommendation(number) => {
                // A key read before the window showed the detached draft
                // still belonged to the vanished comment.
                if !self
                    .comments
                    .presented
                    .as_ref()
                    .is_some_and(|p| p.writing && p.revision == shown.revision)
                {
                    self.said = Some(
                        "Your words are still here. Check the new comment and press Enter again."
                            .into(),
                    );
                    return Vec::new();
                }
                let press = cellix_wire::comments::Press::SaveDetached {
                    draft: *number,
                    text: text.clone(),
                    kind: writing.draft.kind.clone(),
                };
                self.draft_action(0, shown.revision, press)
            }
            Source::Card(card, mode) => {
                let press = cellix_wire::comments::Press::Write {
                    mode: *mode,
                    text: text.clone(),
                    kind: (*mode == Write::Edit && writing.draft.kind != card.thread.kind)
                        .then(|| writing.draft.kind.clone()),
                };
                self.comment_action(replica, shown, card.thread.id, press)
            }
            Source::File {
                id,
                revision,
                from,
                to,
            } => {
                let new = cellix_wire::comments::NewComment {
                    file: writing.draft.file.clone(),
                    from: *from,
                    to: *to,
                    quote: writing.draft.quote.clone(),
                    text: text.clone(),
                    kind: writing.draft.kind.clone(),
                };
                self.serial += 1;
                vec![self.send(*id, *revision, cellix_wire::state::Action::AddComment(new))]
            }
            Source::Output { id, output } => {
                let action = cellix_wire::state::Action::CommentOutput {
                    output: output.clone(),
                    text: text.clone(),
                    kind: writing.draft.kind.clone(),
                };
                self.serial += 1;
                vec![self.send(*id, 0, action)]
            }
            Source::Page {
                id,
                revision,
                bounds,
                quote,
            } => {
                let note = cellix_wire::preview::Note {
                    page: u32::try_from(writing.draft.line).unwrap_or(u32::MAX),
                    bounds: bounds.map(f32::from_bits),
                    quote: quote.clone(),
                    text: text.clone(),
                    kind: writing.draft.kind.clone(),
                };
                let before = replica.preview_marks(*id).cloned();
                self.readers.seek = Some((*id, super::super::preview::Seek::New(before)));
                self.serial += 1;
                vec![self.send(
                    *id,
                    *revision,
                    cellix_wire::state::Action::CommentPage(note),
                )]
            }
        };
        if !out.is_empty()
            && let Some(writing) = self.comments.writing.as_mut()
        {
            writing.pending = Some((self.serial, text, writing.draft.kind.clone()));
        }
        out
    }

    pub(crate) fn comment_reply(&mut self, reply: &Reply) {
        let Some(writing) = self.comments.writing.as_mut() else {
            return;
        };
        if !writing
            .pending
            .as_ref()
            .is_some_and(|(serial, ..)| *serial == reply.serial)
        {
            return;
        }
        let (_, sent, kind) = writing.pending.take().unwrap();
        if reply.outcome != Outcome::Done {
            self.readers.seek = None;
            self.said = reply.correction.clone();
            return;
        }
        if writing.draft.text.text() != sent || writing.draft.kind != kind {
            writing.stale = true;
            self.said = Some("Earlier words saved. Copy your new draft before leaving".into());
        } else {
            self.stop_writing();
        }
    }

    /// Direct menu commands, including clipboard actions, belong to the same
    /// field as keystrokes while a comment is being written.
    pub(in crate::state::window) fn draft_command(&mut self, command: Command) -> Vec<Out> {
        let Some(writing) = self.comments.writing.as_mut() else {
            return Vec::new();
        };
        self.comments.reveal = true;
        let field = &mut writing.draft.text;
        if matches!(command, Command::Copy | Command::Cut) {
            let Some(text) = field.selected().map(str::to_owned) else {
                return Vec::new();
            };
            if command == Command::Cut {
                field.delete_selection();
            }
            return vec![Out::Clipboard(text)];
        }
        field.run(command);
        Vec::new()
    }

    /// Take all input while writing. Scrolling and caret placement stay
    /// local, and a paste, including newlines, never submits the form.
    pub(crate) fn comment_draft_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if let Some(picker) = self.comments.emoji.take() {
            return self.comment_emoji_input(picker, input, measure);
        }
        let out = Vec::new();
        if !self.side.shows(Panel::Comments) || self.layout().side.is_none() {
            self.side.show(Panel::Comments, true);
        }
        match input {
            Input::Key { key: Key::Esc, .. } => return self.cancel_writing(replica),
            Input::Key {
                key: Key::Enter,
                mods,
                repeat,
            } if !mods.shift && !mods.alt => {
                if !repeat {
                    return self.send_comment(replica);
                }
            }
            Input::Key { key: Key::Tab, .. } => {
                self.comments.take_suggestion(0, measure);
                self.comments.reveal = true;
            }
            Input::Key { key, mods, .. } => {
                let event = cellix_wire::key_event(*key, *mods);
                let command = self.bindings.command(event);
                let field = &mut self.comments.writing.as_mut().unwrap().draft.text;
                if *key == Key::Enter {
                    field.insert("\n");
                } else if let Some(command @ (Command::Copy | Command::Cut)) = command {
                    return self.draft_command(command);
                } else {
                    field.key_as(event, command);
                    if *key == Key::Char(':')
                        && measure.shows_emoji()
                        && let Some(emoji) = crate::emoji::close_code_in(field)
                    {
                        self.comments.remember(emoji);
                    }
                }
                self.comments.reveal = true;
            }
            Input::Text(text) => {
                self.comments
                    .writing
                    .as_mut()
                    .unwrap()
                    .draft
                    .text
                    .insert(text);
                self.comments.reveal = true;
            }
            Input::Mouse {
                kind: MouseKind::ScrollUp | MouseKind::ScrollDown,
                steps,
                ..
            } => {
                self.comments.scroll(
                    matches!(
                        input,
                        Input::Mouse {
                            kind: MouseKind::ScrollDown,
                            ..
                        }
                    ),
                    3 * usize::from((*steps).max(1)),
                );
            }
            Input::Mouse {
                kind: kind @ (MouseKind::Left | MouseKind::Drag),
                x,
                y,
                mods,
                ..
            } => {
                let Some(area) = self.layout().side else {
                    return out;
                };
                let pane = panel(area);
                let Some(shown) = &replica.comments else {
                    return out;
                };
                if !pane.contains(*x as u16, *y as u16) {
                    return out;
                }
                let (hit, at, origin) = self.comments.with_list(
                    shown,
                    path(self, replica).as_deref(),
                    self.short_cards(),
                    (area, measure),
                    |list| {
                        let top = self.comments.top;
                        let hit = (*kind == MouseKind::Left)
                            .then(|| threads::hit(pane, list, top, (*x, *y as u16, *y), measure))
                            .flatten();
                        let position = (*x as u16, *y as u16);
                        let origin = if matches!(hit, Some(Press::Emoji | Press::AddPicture)) {
                            threads::emoji_origin(pane, list, top, position, measure)
                        } else {
                            position
                        };
                        (
                            hit,
                            threads::input_place(pane, list, top, (*x, *y as u16), measure, false),
                            origin,
                        )
                    },
                );
                match hit {
                    // The draft keeps the keyboard. Delete on a different
                    // card and the Undo button still belong to that card.
                    Some(Press::Undo | Press::ChooseComments) => {
                        return self.press_comment(replica, area, measure, (*x, *y), mods.shift);
                    }
                    Some(
                        Press::Delete(id)
                        | Press::DeleteReply(id, _)
                        | Press::More(id)
                        | Press::ReplyMore(id, _),
                    ) if self
                        .comments
                        .writing
                        .as_ref()
                        .is_some_and(|w| w.draft.thread != Some(id)) =>
                    {
                        return self.press_comment(replica, area, measure, (*x, *y), mods.shift);
                    }
                    Some(Press::Send) => return self.send_comment(replica),
                    Some(Press::Cancel) => return self.cancel_writing(replica),
                    Some(Press::DraftKind(kind)) => {
                        let draft = &mut self.comments.writing.as_mut().unwrap().draft;
                        draft.kind = if draft.kind == kind {
                            String::new()
                        } else {
                            kind.into()
                        };
                    }
                    Some(Press::Suggested(index)) => {
                        self.comments.take_suggestion(index, measure);
                        self.comments.reveal = true;
                    }
                    Some(Press::Quick(index)) => {
                        if let Some(&emoji) =
                            crate::emoji::quick(&self.comments.recent_emoji).get(index)
                        {
                            self.comments.insert_emoji(emoji);
                        }
                    }
                    Some(Press::AddPicture) if self.comments.can_attach => {
                        self.card_menu(
                            origin,
                            vec![
                                Item::new("From This Project…", LinkPick::ProjectPicture),
                                Item::new("Paste from Clipboard", LinkPick::ClipboardPicture),
                            ],
                            measure,
                        );
                    }
                    Some(Press::Emoji) => {
                        let screen = Rect::new(0, 0, self.size.0, self.size.1);
                        let first = crate::emoji::quick(&self.comments.recent_emoji);
                        let picker = crate::emoji::Picker::new(origin, screen, &first);
                        self.comments.emoji_drag = false;
                        self.comments.emoji = Some(if measure.in_cells() {
                            picker.named()
                        } else {
                            picker
                        });
                    }
                    _ => {
                        if let Some(at) = at {
                            let extend = *kind == MouseKind::Drag || mods.shift;
                            let clicks = if extend {
                                0
                            } else {
                                self.count_press((*x as u16, *y as u16))
                            };
                            let text = &mut self.comments.writing.as_mut().unwrap().draft.text;
                            match clicks {
                                0 => text.select(text.ends().0, at),
                                2 => text.select_word_at(at),
                                3 => text.select_line_at(at),
                                _ => text.set_caret(at),
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }
}
