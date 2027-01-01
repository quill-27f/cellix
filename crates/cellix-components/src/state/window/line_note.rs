//! What a person does on a line of Review's cards, as on frames: a comment on it by its
//! number, Keep or Dismiss on what an agent suggested there, and a double press on its text,
//! which opens the file at it.

use cellix_wire::review::LineNote;
use cellix_wire::state::{Action, ObjectId, Outcome, Reply};

use super::go_to_line::Prompt;
use super::{Out, Window, review_read};
use crate::field::TextBox;
use crate::state::replica::Replica;

/// The line a comment is being written on, as the cards had it.
#[derive(Clone, Debug)]
pub(super) struct Noting {
    page: ObjectId,
    line: u32,
    removed: bool,
    quote: String,
    /// Sent, and not answered yet: the press and its words.
    pending: Option<(u64, String)>,
}

impl Window {
    /// Asks for a comment on a line, in the prompt at the top.
    pub(super) fn comment_on_line(
        &mut self,
        replica: &Replica,
        line: usize,
        quote: String,
        removed: bool,
    ) -> Vec<Out> {
        let Some(page) = self.noting_page(replica) else {
            return Vec::new();
        };
        if (self.review.noting.as_ref()).is_some_and(|n| n.pending.is_some()) {
            return Vec::new();
        }
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        self.review.noting = Some(Noting {
            page,
            line,
            removed,
            quote,
            pending: None,
        });
        self.side.focused = false;
        self.prompt = Some((Prompt::LineNote(line), TextBox::default()));
        Vec::new()
    }

    /// The page in front, where its server takes what's done on a line.
    fn noting_page(&mut self, replica: &Replica) -> Option<ObjectId> {
        if replica.minor < cellix_wire::review::AROUND_SINCE {
            self.said = Some("Update the server to comment from Review".into());
            return None;
        }
        let id = self.review.id?;
        replica.diff(id).map(|_| id)
    }

    /// Enter in that prompt. The words stay with the window until the server has them.
    pub(super) fn send_line_note(&mut self, replica: &Replica, text: String) -> Vec<Out> {
        let Some(mut noting) = self.review.noting.take() else {
            return Vec::new();
        };
        if text.is_empty() {
            return Vec::new();
        }
        let note = LineNote::Write {
            line: noting.line,
            removed: noting.removed,
            quote: noting.quote.clone(),
            text: text.clone(),
        };
        let out = self.act_on(replica, noting.page, Action::CommentLine(note));
        noting.pending = Some((self.serial, text));
        self.review.noting = Some(noting);
        out
    }

    /// A comment refused comes back to its prompt with its words, and says why.
    pub(super) fn line_note_reply(&mut self, reply: &Reply) {
        let Some(noting) = &mut self.review.noting else {
            return;
        };
        if noting.pending.as_ref().map(|(serial, _)| *serial) != Some(reply.serial) {
            return;
        }
        let (_, text) = noting.pending.take().unwrap_or_default();
        if reply.outcome == Outcome::Done || self.prompt.is_some() {
            self.review.noting = None;
            return;
        }
        let mut field = TextBox::default();
        field.insert(&text);
        self.prompt = Some((Prompt::LineNote(noting.line), field));
        self.said.clone_from(&reply.correction);
    }

    /// Keep or Dismiss on a suggestion, with its words as the cards had them.
    pub(super) fn answer_suggestion(&mut self, replica: &Replica, id: u32, keep: bool) -> Vec<Out> {
        let Some(page) = self.noting_page(replica) else {
            return Vec::new();
        };
        let words = (self.review.view.suggested.borrow().iter())
            .find(|s| s.id == id)
            .map(|s| s.text.clone());
        let Some(text) = words else {
            self.said = Some(review_read::CHANGED.into());
            return Vec::new();
        };
        let note = if keep {
            LineNote::Keep { id, text }
        } else {
            LineNote::Dismiss { id, text }
        };
        self.act_on(replica, page, Action::CommentLine(note))
    }

    /// Opens the file the cards show at a line of it, which takes Review away.
    pub(super) fn open_reviewed(&mut self, replica: &Replica, line: usize) -> Vec<Out> {
        let Some(page) = self.noting_page(replica) else {
            return Vec::new();
        };
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        self.act_on(replica, page, Action::CommentLine(LineNote::Open { line }))
    }
}
