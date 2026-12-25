//! Line ends: what comes in as any of the three is `\n`, and goes into a file as the file's own.

use std::borrow::Cow;

use crate::Rope;

/// `text` with each line's end as `\n`. A terminal may send a pasted line's end as a carriage
/// return, which is no line's end to a program that reads the file later.
pub fn plain(text: &str) -> Cow<'_, str> {
    if !text.contains('\r') {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// `text`, as `plain` gives it, with each line's end as `end`.
pub fn ending(text: &str, end: &str) -> String {
    text.replace('\n', end)
}

/// The end of a file's first line, which is the file's own: `\r\n` or `\n`, and `\n` where it has
/// none yet.
pub fn of(rope: &Rope) -> &'static str {
    let first = rope.line(0);
    let len = first.len_chars();
    if len >= 2 && first.char(len - 1) == '\n' && first.char(len - 2) == '\r' {
        "\r\n"
    } else {
        "\n"
    }
}

/// The place before the character that ends at `at`: before both halves of a `\r\n`, which is one
/// line's end.
pub fn before(rope: &Rope, at: usize) -> usize {
    let both = at >= 2 && rope.char(at - 1) == '\n' && rope.char(at - 2) == '\r';
    at.saturating_sub(if both { 2 } else { 1 })
}

/// The place after the character that starts at `at`, by the same rule.
pub fn after(rope: &Rope, at: usize) -> usize {
    let len = rope.len_chars();
    let both = at + 1 < len && rope.char(at) == '\r' && rope.char(at + 1) == '\n';
    (at + if both { 2 } else { 1 }).min(len)
}

/// Whether `at` is between the halves of a `\r\n`, where no caret stands and no edit begins.
pub fn splits(rope: &Rope, at: usize) -> bool {
    at > 0 && at < rope.len_chars() && rope.char(at - 1) == '\r' && rope.char(at) == '\n'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_line_end_is_read_and_a_files_first_is_its_own() {
        assert_eq!(plain("a\rb\r\nc\n\r\rd\r"), "a\nb\nc\n\n\nd\n");
        assert!(matches!(plain("a\nb"), Cow::Borrowed(_)));
        assert_eq!(ending("a\nb\n", "\r\n"), "a\r\nb\r\n");
        for (text, end) in [
            ("", "\n"),
            ("one", "\n"),
            ("a\nb\r\n", "\n"),
            ("a\r\nb\n", "\r\n"),
            ("\r\n", "\r\n"),
            ("a\rb\r\n", "\n"),
        ] {
            assert_eq!(of(&Rope::from_str(text)), end, "{text:?}");
        }
    }

    /// One step over each character, and over a `\r\n` as over one; a `\r` or a `\n` alone, in
    /// either order, is one by itself.
    #[test]
    fn a_line_end_of_two_characters_is_one_step() {
        for (text, places) in [
            ("a\r\nb", vec![0, 1, 3, 4]),
            ("\r\n\r\n", vec![0, 2, 4]),
            ("a\nb", vec![0, 1, 2, 3]),
            ("\n\r", vec![0, 1, 2]),
            ("\r\r\n", vec![0, 1, 3]),
        ] {
            let rope = Rope::from_str(text);
            for two in places.windows(2) {
                assert_eq!(after(&rope, two[0]), two[1], "{text:?}");
                assert_eq!(before(&rope, two[1]), two[0], "{text:?}");
            }
            assert_eq!(before(&rope, 0), 0);
            assert_eq!(after(&rope, rope.len_chars()), rope.len_chars());
        }
    }
}
