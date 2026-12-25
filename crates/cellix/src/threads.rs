//! The comments on a document, beside it: each one a short conversation with whoever's
//! working on it, where the agent's answer lands under the question. Drawn by
//! `cellix_components::threads`, so a state window draws them the same (#115); a card's
//! Markdown is laid out by `card_page::Pages` here.

pub use cellix_components::threads::*;

use cellix_review::threads::{Reply, ReplyId};

/// A reply by its own number, with who wrote it and what: what was opened
/// on it (its menu, the question Delete asks, its words being changed) finds it again after a
/// reply before it went, from another window or an agent, and finds none once it's gone or its
/// words were changed elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyOf {
    pub id: ReplyId,
    pub author: String,
    pub text: String,
}

impl ReplyOf {
    /// The reply at `n`, as it is now.
    pub fn of(replies: &[Reply], n: usize) -> Option<Self> {
        let reply = replies.get(n)?;
        Some(Self {
            id: reply.id,
            author: reply.author.clone(),
            text: reply.text.clone(),
        })
    }

    /// Where it is now.
    pub fn find(&self, replies: &[Reply]) -> Option<usize> {
        let is = |reply: &Reply| reply.id == self.id && reply.text == self.text;
        replies.iter().position(is)
    }
}
