//! A PDF's text layer and places marked on it. Reading the file is the host's job.

use serde::{Deserialize, Serialize};

/// One word of a page's text layer, and the box it stands in.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Left, top, right and bottom in points from the page's top left.
    pub bounds: [f32; 4],
}

/// Words picked from a page, as they read: a space between each, and a word hyphenated at a
/// line's end joined with its rest on the next line, "ler-" and "nen" as "lernen", where the
/// rest starts lower case. A hyphen within a line, or before a capital, is the word's own.
pub fn quote_of(words: &[Word]) -> String {
    let mut quote = String::new();
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            let before = &words[index - 1];
            let height = (before.bounds[3] - before.bounds[1]).max(0.1);
            let next_line = word.bounds[3] - before.bounds[3] > height * 0.5;
            let rest = word.text.chars().next().is_some_and(char::is_lowercase);
            let broken = before.text.chars().count() > 1
                && (before.text.ends_with('-') || before.text.ends_with('\u{AD}'));
            if next_line && rest && broken {
                quote.pop();
            } else {
                quote.push(' ');
            }
        }
        quote.push_str(&word.text);
    }
    quote
}

/// Text as it's compared with a quote, so the same words are found however they were spaced,
/// hyphenated at a line's end, or read by an earlier Cellix: no spaces, and no hyphens.
pub fn squashed(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '\u{AD}')
        .collect()
}

/// One anchor: a passage's words on a page, or a region of one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub id: String,
    /// Counting from one.
    pub page: usize,
    /// Left, top, right and bottom as fractions of the page, 0 to 1 from its top left.
    pub bounds: [f32; 4],
    /// The words it was made on: empty for a region marked on a page with no text layer.
    #[serde(default)]
    pub quote: String,
    /// The comment written on it, as Markdown.
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub at: u64,
    /// The comment this anchor was made with, where it has one: the comment card opens it
    /// here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<u32>,
    /// Set by `placed`, never saved: the words were not found on their page as the PDF stands.
    #[serde(default, skip_serializing_if = "is_false")]
    pub uncertain: bool,
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// The anchors as the document stands: a passage whose words are no longer on its page is
/// marked uncertain and kept; one that is there, and every region, is placed. `pages` holds
/// each page's text as far as it has been read — `Some` with the words, `Some` empty for a
/// page with no text layer such as a scan, and `None` for a page whose text hasn't been read
/// yet. A page not read yet can't make an anchor uncertain, and an empty one was never text
/// to check.
pub fn placed(anchors: &[Anchor], pages: &[Option<String>]) -> Vec<Anchor> {
    anchors
        .iter()
        .map(|anchor| {
            let mut anchor = anchor.clone();
            if !anchor.quote.is_empty()
                && let Some(Some(text)) = pages.get(anchor.page.saturating_sub(1))
                && !text.is_empty()
            {
                // Compared without spaces or hyphens: a quote an earlier Cellix read with
                // spaces between letters, or across a hyphenated line's end, is still there.
                let quote = squashed(&anchor.quote);
                anchor.uncertain = !squashed(text).contains(&quote);
            }
            anchor
        })
        .collect()
}
