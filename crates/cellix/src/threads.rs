//! The comments on a document, beside it: each one a short conversation with whoever's
//! working on it, where the agent's answer lands under the question. Drawn by
//! `cellix_components::threads`, so a state window draws them the same (#115); a card's
//! Markdown is laid out by `card_page::Pages` here.

pub use cellix_components::threads::*;

use cellix_review::threads::Reply;

/// A reply by its place among its comment's replies, and who wrote what when: what was opened
/// on it (its menu, the question Delete asks, its words being changed) finds it again after a
/// reply before it went, from another window or an agent, and finds none once it's gone or its
/// words were changed elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyOf {
    pub n: usize,
    pub at: u64,
    pub author: String,
    pub text: String,
}

impl ReplyOf {
    /// The reply at `n`, as it is now.
    pub fn of(replies: &[Reply], n: usize) -> Option<Self> {
        let reply = replies.get(n)?;
        Some(Self {
            n,
            at: reply.at,
            author: reply.author.clone(),
            text: reply.text.clone(),
        })
    }

    /// Where it is now: its own place while it's still there, or where it moved.
    pub fn find(&self, replies: &[Reply]) -> Option<usize> {
        let is = |reply: &Reply| {
            reply.at == self.at && reply.author == self.author && reply.text == self.text
        };
        if replies.get(self.n).is_some_and(is) {
            return Some(self.n);
        }
        replies.iter().position(is)
    }
}
