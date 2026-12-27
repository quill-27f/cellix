//! Emoji in a comment's words: the whole set by the names GitHub gives them, typed as
//! `:name:`, and the most used a click away. The app's picker lists them from here.

mod picker;
pub use picker::Picker;

use std::borrow::Cow;

use emojis::{Emoji, EmojiVersion};

use crate::field::TextBox;

/// The ones a click away beside a comment being written, until the person's own use says
/// which they reach for.
pub const QUICK: [&str; 8] = ["👍", "💯", "❤️", "🎉", "😄", "👀", "🚀", "✅"];

/// How many letters of a name bring its suggestions up: one would offer something at every
/// `:p` and `:D`.
const SUGGEST_FROM: usize = 2;

fn code_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')
}

/// Whether a `:name:` may start after `before`: at the start of the words, or after anything
/// but a letter, a digit or another colon, so `a::b::c` and 10:30:00 stay as they're typed.
fn may_start(before: Option<char>) -> bool {
    before.is_none_or(|c| !c.is_alphanumeric() && c != ':')
}

/// The emoji to offer: those the emoji font in the binary holds, which is what draws them
/// on a machine with no emoji font of its own. A newer one would show there as a box, and
/// is missing from many terminals too. One typed by its name is still taken. Worked out
/// once: asking the font about each takes a moment.
pub fn offered() -> &'static [&'static Emoji] {
    static OFFERED: std::sync::OnceLock<Vec<&'static Emoji>> = std::sync::OnceLock::new();
    OFFERED.get_or_init(|| {
        emojis::iter()
            .filter(|emoji| emoji.emoji_version() <= EmojiVersion::new(14, 0))
            .filter(|emoji| cellix_render::built_in_emoji_holds(emoji.as_str()))
            .collect()
    })
}

fn named(name: &str) -> Option<&'static Emoji> {
    emojis::get_by_shortcode(&name.to_ascii_lowercase())
}

/// The name being typed at the caret, as `:roc`: where its colon is, and its letters so far.
pub fn open_code(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let colon = before.rfind(':')?;
    let name = &before[colon + 1..];
    let whole = !name.is_empty() && name.chars().all(code_char);
    (whole && may_start(before[..colon].chars().next_back())).then_some((colon, name))
}

/// Turns the `:name:` that ends at the caret into its emoji, as its second colon is typed.
/// Returns the emoji when it did.
pub fn close_code(text: &mut String, caret: &mut usize) -> Option<&'static str> {
    let inner = text.get(..*caret)?.strip_suffix(':')?;
    let (colon, name) = open_code(inner, inner.len())?;
    let emoji = named(name)?.as_str();
    text.replace_range(colon..*caret, emoji);
    *caret = colon + emoji.len();
    Some(emoji)
}

/// `close_code` for a box being written in: the `:name:` before its caret becomes its emoji,
/// as one step of undo.
pub fn close_code_in(field: &mut TextBox) -> Option<&'static str> {
    let caret = field.caret();
    let inner = field.text().get(..caret)?.strip_suffix(':')?;
    let (colon, name) = open_code(inner, inner.len())?;
    let emoji = named(name)?.as_str();
    field.replace(colon, caret, emoji);
    Some(emoji)
}

/// Words with each `:name:` in them shown as its emoji: an agent's answer may spell them out.
pub fn expand(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let (mut copied, mut from) = (0, 0);
    while let Some(found) = text[from..].find(':') {
        let colon = from + found;
        let after = &text[colon + 1..];
        let length = after.find(|c: char| !code_char(c)).unwrap_or(after.len());
        let end = colon + 1 + length + 1;
        let closes = length > 0 && after[length..].starts_with(':');
        // Nothing may run on from it either: `:x::y` is a path, not a cross.
        let alone = may_start(text[..colon].chars().next_back())
            && may_start(text.get(end..).and_then(|rest| rest.chars().next()));
        match named(&after[..length]).filter(|_| closes && alone) {
            Some(emoji) => {
                out.push_str(&text[copied..colon]);
                out.push_str(emoji.as_str());
                (copied, from) = (end, end);
            }
            None => from = colon + 1,
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// How well a name answers what's typed: the name itself, one that starts with it, a word of
/// it that does, or one that only holds it.
pub fn rank(typed: &str, name: &str) -> Option<u8> {
    if name == typed {
        Some(0)
    } else if name.starts_with(typed) {
        Some(1)
    } else if name
        .split([' ', '_', '-'])
        .any(|word| word.starts_with(typed))
    {
        Some(2)
    } else {
        name.contains(typed).then_some(3)
    }
}

/// The emoji whose names answer what's typed after a colon, each with the name that did:
/// the name itself first, then those in `first`, then short names before long.
pub fn suggest(
    typed: &str,
    first: &[&'static str],
    limit: usize,
) -> Vec<(&'static str, &'static str)> {
    let typed = typed.to_ascii_lowercase();
    if typed.len() < SUGGEST_FROM {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (order, emoji) in offered().iter().enumerate() {
        let best = emoji
            .shortcodes()
            .filter_map(|code| Some((rank(&typed, code)?, code.len(), code)))
            .min();
        if let Some((rank, length, code)) = best {
            let reached_for = !first.contains(&emoji.as_str());
            let exact = rank != 0;
            found.push((
                (exact, rank > 1, reached_for, rank, length, order),
                emoji.as_str(),
                code,
            ));
        }
    }
    found.sort();
    found.truncate(limit);
    found
        .into_iter()
        .map(|(_, emoji, code)| (emoji, code))
        .collect()
}

/// An emoji's own string in the set, for one written with or without its variation mark.
pub fn known(emoji: &str) -> Option<&'static str> {
    emojis::get(emoji).map(Emoji::as_str)
}

/// The two columns a quick reaction has in a basic terminal. Clicking
/// still inserts its Unicode value. The full picker shows names.
pub fn short(emoji: &str) -> &str {
    match emoji {
        "👍" => "+1",
        "💯" => "OK",
        "❤️" | "♥️" => "<3",
        "🎉" => "!!",
        "😄" => ":D",
        "👀" => "oo",
        "🚀" => ">>",
        "✅" => "V",
        _ => emojis::get(emoji)
            .and_then(Emoji::shortcode)
            .unwrap_or("..")
            .get(..2)
            .unwrap_or(".."),
    }
}

/// The eight that stand beside a comment being written: the ones last used, then the usual.
pub fn quick(used: &[&'static str]) -> [&'static str; 8] {
    let mut out = QUICK;
    let all = used
        .iter()
        .copied()
        .chain(QUICK.iter().filter_map(|usual| known(usual)))
        .fold(Vec::new(), |mut all: Vec<&'static str>, emoji| {
            if !all.contains(&emoji) {
                all.push(emoji);
            }
            all
        });
    for (place, emoji) in out.iter_mut().zip(all) {
        *place = emoji;
    }
    out
}
