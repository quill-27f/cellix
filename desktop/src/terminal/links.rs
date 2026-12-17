//! Links in Desktop's own shell panel: a web address or a path its output names, which
//! Ctrl+click or Cmd+click opens, as it does in Cellix's own terminals (#118).

/// What a press on a shell's words opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Url(String),
    /// A path as the shell printed it, and the line it names after a colon.
    File {
        path: String,
        line: Option<usize>,
    },
}

/// Letters a path is made of.
fn in_path(c: char) -> bool {
    c.is_alphanumeric() || "._-/~+@%".contains(c)
}

/// The link under `column` (in characters) of `row`, and the columns it spans, end excluded.
/// A web address runs to the next space, less the punctuation that closes a sentence or a
/// quote. A path is a run of a path's letters with a slash or an extension, and may carry
/// `:line` or `:line:column`.
pub fn at(row: &str, column: usize) -> Option<(Link, usize, usize)> {
    let chars: Vec<char> = row.chars().collect();
    if chars.get(column).is_none_or(|c| c.is_whitespace()) {
        return None;
    }
    let start = (0..column)
        .rev()
        .find(|&i| chars[i].is_whitespace())
        .map_or(0, |i| i + 1);
    let end = (column..chars.len())
        .find(|&i| chars[i].is_whitespace())
        .unwrap_or(chars.len());
    let word: String = chars[start..end].iter().collect();
    for scheme in ["https://", "http://"] {
        if let Some(byte) = word.find(scheme) {
            let from = start + word[..byte].chars().count();
            let mut to = end;
            while to > from && ".,;:!?'\"”’>]}".contains(chars[to - 1]) {
                to -= 1;
            }
            let url: String = chars[from..to].iter().collect();
            if to > from && chars[to - 1] == ')' && !url.contains('(') {
                to -= 1;
            }
            if (from..to).contains(&column) && to - from > scheme.len() {
                return Some((Link::Url(chars[from..to].iter().collect()), from, to));
            }
        }
    }
    if !in_path(chars[column]) {
        return None;
    }
    let mut from = (start..column)
        .rev()
        .find(|&i| !in_path(chars[i]))
        .map_or(start, |i| i + 1);
    let mut to = (column..end).find(|&i| !in_path(chars[i])).unwrap_or(end);
    // A sentence's full stop, or a "./" or "../" that leads nowhere, isn't the path.
    while to > from && chars[to - 1] == '.' {
        to -= 1;
    }
    while from < to && chars[from] == '-' {
        from += 1;
    }
    if !(from..to).contains(&column) {
        return None;
    }
    let path: String = chars[from..to].iter().collect();
    let name = path.rsplit('/').next().unwrap_or("");
    let extension = name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && ext.chars().next().is_some_and(char::is_alphabetic)
            && ext.chars().all(char::is_alphanumeric)
    });
    if !(path.contains('/') && path.chars().any(char::is_alphanumeric)) && !extension {
        return None;
    }
    // `:12` or `:12:5` after it names a line.
    let digits = |at: usize| {
        let n = (at..end).take_while(|&i| chars[i].is_ascii_digit()).count();
        (n > 0).then(|| (chars[at..at + n].iter().collect::<String>(), at + n))
    };
    let mut line = None;
    let mut last = to;
    if chars.get(to) == Some(&':')
        && let Some((number, after)) = digits(to + 1)
    {
        line = number.parse().ok();
        last = after;
        if chars.get(after) == Some(&':')
            && let Some((_, after)) = digits(after + 1)
        {
            last = after;
        }
    }
    Some((Link::File { path, line }, from, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(row: &str, word: &str) -> Option<Link> {
        let column = row[..row.find(word).unwrap()].chars().count() + 1;
        at(row, column).map(|(link, ..)| link)
    }

    fn file(path: &str, line: Option<usize>) -> Option<Link> {
        Some(Link::File {
            path: path.into(),
            line,
        })
    }

    #[test]
    fn a_shells_words_name_web_addresses_and_paths_with_their_lines() {
        let url = |u: &str| Some(Link::Url(u.into()));
        assert_eq!(
            link("see https://example.com/a.", "https"),
            url("https://example.com/a")
        );
        assert_eq!(
            link("(at https://example.com/b)", "example"),
            url("https://example.com/b")
        );
        assert_eq!(
            link("“http://x.dev/q?a=1”", "x.dev"),
            url("http://x.dev/q?a=1")
        );
        assert_eq!(
            link("● Write(docs/plan.md)", "docs"),
            file("docs/plan.md", None)
        );
        assert_eq!(
            link("  ⎿  Wrote 2 lines to report.md", "report"),
            file("report.md", None)
        );
        assert_eq!(
            link("error at src/main.rs:42:7: oops", "main"),
            file("src/main.rs", Some(42))
        );
        assert_eq!(
            link("I put it in docs/plan.md.", "plan"),
            file("docs/plan.md", None)
        );
        assert_eq!(link("cd ~/dev/orchard", "dev"), file("~/dev/orchard", None));
        assert_eq!(link("ran 2 tests in 0.5s", "tests"), None);
        assert_eq!(link("ran 2 tests in 0.5s", "0.5s"), None);
        assert_eq!(link("nothing here", "here"), None);
        assert_eq!(link("$ ls -la", "-la"), None);
        // The span covers the line too, so the underline reaches it.
        let row = "at src/a.rs:3 here";
        let (_, from, to) = at(row, 4).unwrap();
        assert_eq!((from, to), (3, 13));
    }
}
