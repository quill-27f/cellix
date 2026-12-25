//! Drawing runs on every frame, on the loop that reads keys: a file read or a process started
//! there is a stall the person feels, and grows with their project. This reads the drawing code
//! (every `fn draw…` and `fn paint…`, with comments, strings and tests blanked out) and fails
//! on any call that reaches the disk or another process, in it or in a function it calls on
//! `self`, however far down. What drawing needs from those is
//! fetched beside the loop and kept, as the tree and git are.

use std::path::{Path, PathBuf};

/// Calls drawing must never make, and why each is here.
const FORBIDDEN: &[(&str, &str)] = &[
    ("std::fs", "the disk"),
    ("fs::", "the disk"),
    ("File::", "the disk"),
    (".metadata(", "the disk"),
    ("read_dir(", "the disk"),
    ("read_to_string(", "the disk"),
    ("canonicalize(", "the disk"),
    ("Command::new", "another process"),
    (
        "process_group_leader",
        "the terminal's foreground, a system call",
    ),
    ("thread::spawn", "a thread a frame"),
];

/// The crates whose drawing is checked.
const CRATES: &[&str] = &["cellix", "cellix-render"];

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// The text with comments, string and character literals blanked to spaces, keeping every
/// line where it was, so a forbidden word in a doc comment or a message isn't a call.
fn blanked(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if c == 'r' && (next == Some('"') || next == Some('#')) && !ident(&chars, i) {
            // A raw string: r"…", r#"…"#.
            let mut j = i + 1;
            let mut hashes = 0;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if chars.get(j) != Some(&'"') {
                out.push(c);
                i += 1;
                continue;
            }
            let end: String = std::iter::once('"')
                .chain(std::iter::repeat_n('#', hashes))
                .collect();
            let rest: String = chars[j + 1..].iter().collect();
            let length = rest
                .find(&end)
                .map_or(rest.chars().count(), |at| rest[..at].chars().count());
            let stop = (j + 1 + length + 1 + hashes).min(chars.len());
            for &c in &chars[i..stop] {
                out.push(blank(c));
            }
            i = stop;
        } else if c == '"' {
            out.push(' ');
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    out.push(' ');
                    i += 1;
                }
                if i < chars.len() {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
            out.push(' ');
            i += 1;
        } else if c == '\'' && is_char_literal(&chars, i) {
            // `'\''` and `'\u{2502}'` close at the first quote after the escape's first letter.
            let stop = if chars[i + 1] == '\\' {
                (i + 3..chars.len())
                    .find(|&j| chars[j] == '\'')
                    .map_or(i + 1, |j| j + 1)
            } else {
                i + 3
            };
            for &c in &chars[i..stop] {
                out.push(blank(c));
            }
            i = stop;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Whether the character before `i` continues an identifier, as in `for` or `bar"`.
fn ident(chars: &[char], i: usize) -> bool {
    i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_')
}

/// A quote that opens a character literal, not a lifetime: `'a'`, `'\n'`, `'\''`.
fn is_char_literal(chars: &[char], i: usize) -> bool {
    matches!(
        (chars.get(i + 1), chars.get(i + 2)),
        (Some('\\'), _) | (Some(_), Some('\''))
    )
}

/// The text before the file's test module: a `#[cfg(test)]` on a `mod`.
fn without_tests(text: &str) -> &str {
    let mut from = 0;
    while let Some(at) = text[from..].find("#[cfg(test)]") {
        let start = from + at;
        let after = text[start + "#[cfg(test)]".len()..].trim_start();
        if after.starts_with("mod ") {
            return &text[..start];
        }
        from = start + 1;
    }
    text
}

/// Whether a function of this name draws.
fn draws(name: &str) -> bool {
    name.starts_with("draw") || name.starts_with("paint")
}

/// The functions `body` calls on `self`, by name.
fn called(body: &str) -> Vec<&str> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    (body.match_indices("self"))
        .filter(|(at, _)| !body[..*at].ends_with(word))
        .filter_map(|(at, _)| {
            let rest = body[at + 4..].trim_start().strip_prefix('.')?.trim_start();
            let end = rest.find(|c: char| !word(c))?;
            rest[end..].starts_with('(').then_some(&rest[..end])
        })
        .collect()
}

/// Each function in `text`, as its name, first line and body.
fn functions(text: &str) -> Vec<(String, usize, String)> {
    let mut found = Vec::new();
    let mut from = 0;
    let (mut counted, mut line) = (0, 1);
    while let Some(at) = text[from..].find("fn ") {
        let start = from + at;
        from = start + 3;
        if start > 0
            && text[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let name: String = text[start + 3..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        // The body: from the first brace after the signature to the one that closes it. A
        // `;` first is a declaration in a trait, with no body; one inside brackets, as in
        // `[u8; 4]`, is part of a type.
        let rest = &text[start..];
        let mut nested = 0i32;
        let open = rest.char_indices().find(|&(_, c)| {
            match c {
                '(' | '[' => nested += 1,
                ')' | ']' => nested -= 1,
                _ => {}
            }
            nested == 0 && (c == '{' || c == ';')
        });
        let Some((open, '{')) = open else {
            continue;
        };
        let mut depth = 0;
        let mut end = rest.len();
        for (index, c) in rest[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + index + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        line += text[counted..start].matches('\n').count();
        counted = start;
        found.push((name, line, rest[..end].to_string()));
    }
    found
}

#[test]
fn drawing_never_reaches_the_disk_or_another_process() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for name in CRATES {
        sources(&root.join(name).join("src"), &mut files);
    }
    files.sort();
    // Every function, by its file and name; a test's own file has none that drawing calls.
    let mut all = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let code = blanked(without_tests(&text));
        let test = (file.file_stem()).is_some_and(|name| name.to_string_lossy().contains("tests"));
        for (name, line, body) in functions(&code) {
            if draws(&name) || !test {
                all.push((file, name, line, body));
            }
        }
    }
    let mut by_name: std::collections::HashMap<&str, Vec<usize>> = Default::default();
    for (at, (_, name, ..)) in all.iter().enumerate() {
        by_name.entry(name).or_default().push(at);
    }
    // From each that draws to what it calls: the one of that name in its own file, or the only
    // one there is. A name with more is another type's as likely as not.
    let mut ways: Vec<(usize, String)> = (all.iter().enumerate())
        .filter(|(_, (_, name, ..))| draws(name))
        .map(|(at, (_, name, ..))| (at, name.clone()))
        .collect();
    let mut met: std::collections::HashSet<usize> = ways.iter().map(|(at, _)| *at).collect();
    let checked = ways.len();
    let mut bad = Vec::new();
    let mut next = 0;
    while let Some((at, way)) = ways.get(next).cloned() {
        next += 1;
        let (file, _, line, body) = &all[at];
        for (call, reaches) in FORBIDDEN {
            if body.contains(call) {
                let shown = file.strip_prefix(&root).unwrap_or(file).display();
                bad.push(format!(
                    "{shown}:{line} {way} calls {call}, which reaches {reaches}"
                ));
            }
        }
        for name in called(body) {
            let named = by_name.get(name).map_or(&[][..], Vec::as_slice);
            let here: Vec<usize> = (named.iter().copied())
                .filter(|other| all[*other].0 == *file)
                .collect();
            let one = match (here.as_slice(), named) {
                ([one], _) | ([], [one]) => *one,
                _ => continue,
            };
            if met.insert(one) {
                ways.push((one, format!("{way} > {name}")));
            }
        }
    }
    assert!(
        checked > 120,
        "only {checked} drawing functions found: the scan is broken"
    );
    assert!(
        met.len() > checked * 2,
        "only {} functions reached from them: the scan is broken",
        met.len()
    );
    assert!(
        bad.is_empty(),
        "drawing must not wait on the disk or a process:\n{}",
        bad.join("\n")
    );
}

/// The scan itself: comments, strings and tests don't count; a body does.
#[test]
fn the_scan_finds_a_call_in_a_body_and_nowhere_else() {
    let text = r##"
/// Calls std::fs::read in a comment.
fn draw_one(grid: &mut Grid) {
    let label = "std::fs::read";
    let c = '"';
    let r = r#"Command::new("x")"#;
    grid.put(label);
}
fn paint_two() {
    let text = std::fs::read_to_string("a").unwrap();
}
fn layout() { std::fs::read("b"); }
#[cfg(test)]
mod tests { fn draw_test() { std::fs::read("c"); } }
"##;
    let code = blanked(without_tests(text));
    let found = functions(&code);
    let names: Vec<&str> = found.iter().map(|(n, ..)| n.as_str()).collect();
    assert_eq!(names, ["draw_one", "paint_two", "layout"]);
    let lines: Vec<usize> = found.iter().map(|(_, line, _)| *line).collect();
    assert_eq!(lines, [3, 9, 12]);
    assert!(draws(names[0]) && draws(names[1]) && !draws(names[2]));
    assert!(!found[0].2.contains("fs::") && !found[0].2.contains("Command::new"));
    assert!(found[1].2.contains("std::fs"));
}

/// What a body calls on `self` is followed, over a line's end too; a field, another value's
/// call and a name that only ends in `self` aren't.
#[test]
fn the_scan_follows_what_is_called_on_self() {
    let body = "{ self.one(1); self\n    .two(); self.three.four(); it.five(); myself.six(); }";
    assert_eq!(called(body), ["one", "two"]);
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
