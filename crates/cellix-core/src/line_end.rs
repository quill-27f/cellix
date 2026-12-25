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
}
