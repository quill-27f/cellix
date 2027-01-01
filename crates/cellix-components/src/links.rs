//! What a press on words names: a web address, or a file and the line it names, as a
//! program's output, a chat and a page print them. The frame route and a state window read
//! words the same way.

/// What ends a path in a line of output: spaces, quotes (curly ones too, as an agent writes
/// them), brackets, and a table's lines.
fn path_edge(c: &char) -> bool {
    c.is_whitespace() || "\"'`()[]<>,“”‘’│".contains(*c)
}

/// The file, and the line it names when it names one, that the word at char `at` of `line`
/// is: a chat's output and a page's words are read the same way. A sentence may end on it, as
/// "I wrote docs/plan.md.", so what ends a sentence after it isn't its name's.
pub fn place_in(line: &str, at: usize) -> Option<(String, Option<usize>)> {
    let chars: Vec<char> = line.chars().collect();
    if chars.get(at).is_none_or(path_edge) {
        return None;
    }
    let start = chars[..at].iter().rposition(path_edge).map_or(0, |i| i + 1);
    let end = chars[at..]
        .iter()
        .position(path_edge)
        .map_or(chars.len(), |i| at + i);
    let word: String = chars[start..end].iter().collect();
    place_of(word.trim_end_matches(['.', ';', '!', '?']))
}

/// What a page's words name, before the host looks the file up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageLink {
    Address(String),
    Beside(String),
    Path(String, Option<usize>),
    /// A paper's citation or reference, by its key.
    Key {
        key: String,
        label: bool,
    },
}

/// What a page's link goes to, as its menu names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Web,
    File,
    Reference,
    Label,
}

impl PageLink {
    pub fn from_address(address: String) -> Self {
        // A scheme starts with a letter. A suffix such as guide.md:12 is a line.
        if address.split_once(':').is_some_and(|(scheme, rest)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                && !rest
                    .split(':')
                    .next()
                    .is_some_and(|n| n.parse::<u32>().is_ok())
                && !(scheme.len() == 1 && rest.starts_with(['/', '\\']))
        }) {
            Self::Address(address)
        } else {
            Self::Beside(address)
        }
    }

    /// A client can recognise a likely path. Only the host knows whether it exists.
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Address(_) => Some(Kind::Web),
            Self::Beside(_) => Some(Kind::File),
            Self::Key { label: true, .. } => Some(Kind::Label),
            Self::Key { label: false, .. } => Some(Kind::Reference),
            // A decimal in a data sheet or a Markdown table is not a file
            // extension. An explicit link still names even a numeric file.
            Self::Path(file, None) if file.parse::<f64>().is_ok() => None,
            Self::Path(file, line) => (line.is_some()
                || file.contains(['/', '\\'])
                || file
                    .rsplit_once('.')
                    .is_some_and(|(stem, end)| !stem.is_empty() && !end.is_empty()))
            .then_some(Kind::File),
        }
    }
}

pub fn web_address(address: &str) -> bool {
    (address.starts_with("https://") || address.starts_with("http://"))
        && !address.chars().any(|c| c.is_control() || c.is_whitespace())
        && url::Url::parse(address).is_ok_and(|url| url.has_host())
}

/// A word as a file and the line it names, as in `src/main.rs:12:5`.
fn place_of(word: &str) -> Option<(String, Option<usize>)> {
    let word = word.trim_end_matches(':');
    let mut parts = word.split(':');
    let file = parts.next().filter(|f| !f.is_empty())?.to_string();
    Some((file, parts.next().and_then(|n| n.parse().ok())))
}

/// Every `file:line` a piece of output names, in order, as tracebacks and compilers print
/// them.
pub fn places_in(text: &str) -> Vec<(String, usize)> {
    let mut places = Vec::new();
    for word in text.split(|c: char| path_edge(&c)) {
        // A sentence may end on one: `failed at src/main.rs:12.`
        if let Some((file, Some(line))) = place_of(word.trim_end_matches('.')) {
            places.push((file, line));
        }
    }
    places
}

/// Each web address in a run of words, as the bytes it takes: `http://` or `https://` to the
/// next space, without the stop or bracket a sentence puts after it.
pub fn web_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("http") {
        let start = from + found;
        let rest = &text[start..];
        let starts_word = text[..start]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric());
        if !starts_word || !(rest.starts_with("http://") || rest.starts_with("https://")) {
            from = start + 4;
            continue;
        }
        let run = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let link =
            rest[..run].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '"', '\'']);
        // The scheme alone links to nothing.
        if link.len() > "https://".len() {
            spans.push((start, start + link.len()));
        }
        from = start + run.max(4);
    }
    spans
}
