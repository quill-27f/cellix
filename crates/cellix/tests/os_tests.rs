//! CI's Linux check and the Mac's `harness/x verify` both want every passing feature's test
//! named in their log, as ok or ignored. A test compiled on one system only is missing from
//! the other's log, and fails the gate there: 0.35.0's two launchd tests failed the Linux check
//! after passing every gate on the Mac. This reads every test in the workspace with the
//! `#[cfg]`s over it, its own, its modules' and its files', and fails on a feature's test that
//! Linux or macOS would leave out. A test for one system keeps a wrapper that exists on every
//! one, ignored where it can't run:
//!
//! ```text
//! #[test]
//! #[cfg_attr(not(target_os = "macos"), ignore = "launchd jobs are macOS's")]
//! fn a_test() {
//!     #[cfg(target_os = "macos")]
//!     a_test_on_macos();
//! }
//! ```

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The systems whose logs must name every feature's test. Windows is paused.
const SYSTEMS: &[&str] = &["linux", "macos"];

/// A test function and the `cfg` predicates over it, outermost first.
#[derive(Debug, Clone)]
struct Found {
    name: String,
    file: PathBuf,
    line: usize,
    cfgs: Vec<String>,
}

/// A `mod name;` naming another file, with the predicates over the declaration.
struct Declared {
    file: PathBuf,
    cfgs: Vec<String>,
}

/// What one file holds: its tests, the files its `mod` declarations bring in, and the
/// predicates its own `#![cfg]` puts over everything in it.
#[derive(Default)]
struct Scan {
    tests: Vec<Found>,
    declared: Vec<Declared>,
    inner: Vec<String>,
}

/// The text with comments and the insides of string and character literals blanked to
/// spaces, one character for one, so braces and words in them don't count and every
/// position is the same as in the original.
fn blanked(chars: &[char]) -> Vec<char> {
    let mut out = Vec::with_capacity(chars.len());
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut i = 0;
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
                    out.extend([' ', ' ']);
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.extend([' ', ' ']);
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if (c == 'r' || c == 'b') && !continues_word(chars, i) && raw_start(chars, i) {
            // r"…", r#"…"#, br"…": the quote, then the same number of hashes, closes it.
            let mut j = i + 1;
            if chars[j] == 'r' {
                j += 1;
            }
            let mut hashes = 0;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            out.extend(chars[i..=j].iter().copied());
            i = j + 1;
            while i < chars.len() {
                if chars[i] == '"' && (1..=hashes).all(|k| chars.get(i + k) == Some(&'#')) {
                    break;
                }
                out.push(blank(chars[i]));
                i += 1;
            }
            let stop = (i + 1 + hashes).min(chars.len());
            out.extend(chars[i..stop].iter().copied());
            i = stop;
        } else if c == '"' {
            out.push('"');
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
            if i < chars.len() {
                out.push('"');
                i += 1;
            }
        } else if c == '\'' && char_literal(chars, i) {
            let stop = if chars[i + 1] == '\\' {
                (i + 3..chars.len())
                    .find(|&j| chars[j] == '\'')
                    .map_or(i + 1, |j| j + 1)
            } else {
                i + 3
            };
            out.push('\'');
            out.extend(chars[i + 1..stop - 1].iter().map(|&c| blank(c)));
            out.push('\'');
            i = stop;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn continues_word(chars: &[char], i: usize) -> bool {
    i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_')
}

fn raw_start(chars: &[char], i: usize) -> bool {
    let mut j = i + 1;
    if chars[i] == 'b' {
        if chars.get(j) != Some(&'r') {
            return false;
        }
        j += 1;
    }
    while chars.get(j) == Some(&'#') {
        j += 1;
    }
    chars.get(j) == Some(&'"')
}

/// A quote that opens a character literal, not a lifetime: `'a'`, `'\n'`, `'\''`.
fn char_literal(chars: &[char], i: usize) -> bool {
    matches!(
        (chars.get(i + 1), chars.get(i + 2)),
        (Some('\\'), _) | (Some(_), Some('\''))
    )
}

/// The index just past the bracket that closes the one at `open`.
fn closing(text: &[char], open: usize) -> usize {
    let (up, down) = match text[open] {
        '[' => ('[', ']'),
        '(' => ('(', ')'),
        _ => ('{', '}'),
    };
    let mut depth = 0;
    for (k, &c) in text.iter().enumerate().skip(open) {
        if c == up {
            depth += 1;
        } else if c == down {
            depth -= 1;
            if depth == 0 {
                return k + 1;
            }
        }
    }
    text.len()
}

fn word_at(text: &[char], at: usize) -> String {
    text[at..]
        .iter()
        .take_while(|c| c.is_alphanumeric() || **c == '_')
        .collect()
}

/// The predicate of a `cfg(…)` attribute, or nothing for any other attribute.
fn predicate(attribute: &str) -> Option<String> {
    let squeezed: String = attribute.split_whitespace().collect::<Vec<_>>().join(" ");
    let rest = squeezed.strip_prefix("cfg")?.trim_start();
    let inside = rest.strip_prefix('(')?.strip_suffix(')')?;
    Some(inside.trim().to_string())
}

fn is_test_attribute(attribute: &str) -> bool {
    let attribute = attribute.trim();
    attribute == "test" || attribute.ends_with("::test") || attribute.starts_with("test_case")
}

/// Reads one file. `dir` is where its `mod name;` declarations look for their files.
fn scan(path: &Path, source: &str, dir: &Path) -> Scan {
    let original: Vec<char> = source.chars().collect();
    let text = blanked(&original);
    let lines: Vec<usize> = (0..original.len())
        .filter(|&k| original[k] == '\n')
        .collect();
    let mut found = Scan::default();
    // Each open brace: the predicates its item had, and, for an inline module, its name.
    let mut scopes: Vec<(Vec<String>, Option<String>)> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut is_test = false;
    // An item's attributes hold until its body opens or it ends; `mod name` says the body
    // that opens next is that module's.
    let mut module: Option<String> = None;
    let over = |scopes: &[(Vec<String>, Option<String>)], pending: &[String]| -> Vec<String> {
        scopes
            .iter()
            .flat_map(|(cfgs, _)| cfgs.iter().cloned())
            .chain(pending.iter().cloned())
            .collect()
    };
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == '#' && text.get(i + 1) == Some(&'!') && text.get(i + 2) == Some(&'[') {
            let end = closing(&text, i + 2);
            let attribute: String = original[i + 3..end - 1].iter().collect();
            if let Some(p) = predicate(&attribute) {
                if scopes.is_empty() {
                    found.inner.push(p);
                } else if let Some(last) = scopes.last_mut() {
                    last.0.push(p);
                }
            }
            i = end;
        } else if c == '#' && text.get(i + 1) == Some(&'[') {
            let end = closing(&text, i + 1);
            let attribute: String = original[i + 2..end - 1].iter().collect();
            if let Some(p) = predicate(&attribute) {
                pending.push(p);
            } else if is_test_attribute(&attribute) {
                is_test = true;
            }
            i = end;
        } else if c == '{' {
            scopes.push((std::mem::take(&mut pending), module.take()));
            is_test = false;
            i += 1;
        } else if c == '}' {
            scopes.pop();
            pending.clear();
            is_test = false;
            module = None;
            i += 1;
        } else if c == ';' {
            if let Some(name) = module.take() {
                let mut base = dir.to_path_buf();
                for (_, inline) in &scopes {
                    if let Some(inline) = inline {
                        base.push(inline);
                    }
                }
                let file = [
                    base.join(format!("{name}.rs")),
                    base.join(&name).join("mod.rs"),
                ]
                .into_iter()
                .find(|f| f.exists())
                .unwrap_or_else(|| base.join(format!("{name}.rs")));
                found.declared.push(Declared {
                    file,
                    cfgs: over(&scopes, &pending),
                });
            }
            pending.clear();
            is_test = false;
            i += 1;
        } else if (c.is_alphabetic() || c == '_') && !continues_word(&text, i) {
            let word = word_at(&text, i);
            let after = i + word.len();
            let next = (after..text.len()).find(|&k| !text[k].is_whitespace());
            match word.as_str() {
                "fn" => {
                    if let Some(at) = next {
                        let name = word_at(&text, at);
                        if is_test && !name.is_empty() {
                            found.tests.push(Found {
                                name,
                                file: path.to_path_buf(),
                                line: lines.partition_point(|&k| k < i) + 1,
                                cfgs: over(&scopes, &pending),
                            });
                        }
                    }
                }
                "mod" => {
                    if let Some(at) = next {
                        let name = word_at(&text, at);
                        // `#[path = "…"]` points the declaration at a file of its own.
                        module = Some(name);
                    }
                }
                _ => {}
            }
            i = after;
        } else {
            i += 1;
        }
    }
    found
}

/// The `#[path = "…"]` attributes in a file, by the module each one names.
fn paths(source: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut rest = source;
    while let Some(at) = rest.find("#[path") {
        rest = &rest[at + 6..];
        let Some(open) = rest.find('"') else { break };
        let Some(close) = rest[open + 1..].find('"') else {
            break;
        };
        let file = rest[open + 1..open + 1 + close].to_string();
        let after = &rest[open + 1 + close..];
        if let Some(m) = after.find("mod ") {
            let name: String = after[m + 4..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            found.insert(name, file);
        }
    }
    found
}

/// Whether a `cfg` predicate holds when building for `os`. Features and anything else this
/// doesn't know count as on: they are the same on both systems.
fn holds(predicate: &str, os: &str) -> bool {
    let chars: Vec<char> = predicate.chars().collect();
    let mut at = 0;
    evaluate(&chars, &mut at, os)
}

fn skip_space(chars: &[char], at: &mut usize) {
    while *at < chars.len() && chars[*at].is_whitespace() {
        *at += 1;
    }
}

fn evaluate(chars: &[char], at: &mut usize, os: &str) -> bool {
    skip_space(chars, at);
    let word = word_at(chars, *at);
    *at += word.len();
    skip_space(chars, at);
    match (word.as_str(), chars.get(*at)) {
        ("any" | "all" | "not", Some('(')) => {
            *at += 1;
            let mut values = Vec::new();
            loop {
                skip_space(chars, at);
                if chars.get(*at) == Some(&')') {
                    *at += 1;
                    break;
                }
                if *at >= chars.len() {
                    break;
                }
                values.push(evaluate(chars, at, os));
                skip_space(chars, at);
                if chars.get(*at) == Some(&',') {
                    *at += 1;
                }
            }
            match word.as_str() {
                "any" => values.iter().any(|&v| v),
                "all" => values.iter().all(|&v| v),
                _ => !values.first().copied().unwrap_or(false),
            }
        }
        (key, Some('=')) => {
            *at += 1;
            skip_space(chars, at);
            let mut value = String::new();
            if chars.get(*at) == Some(&'"') {
                *at += 1;
                while *at < chars.len() && chars[*at] != '"' {
                    value.push(chars[*at]);
                    *at += 1;
                }
                *at += 1;
            }
            match key {
                "target_os" => value == os,
                "target_family" => value == "unix",
                "target_vendor" => (value == "apple") == (os == "macos"),
                "target_env" => os == "linux" && value == "gnu",
                _ => true,
            }
        }
        ("unix", _) => true,
        ("windows", _) => false,
        _ => true,
    }
}

/// Every test under `root`, with the predicates over each, its files' included.
fn tests_under(root: &Path) -> Vec<Found> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path
                    .file_name()
                    .is_some_and(|n| n != "target" && n != "fixtures")
                {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    let mut scans = HashMap::new();
    for file in &files {
        let Ok(source) = std::fs::read_to_string(file) else {
            continue;
        };
        let parent = file.parent().unwrap_or(root);
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        // A crate's root and a `mod.rs` find their modules beside them; another file, in a
        // folder of its own name. Every file in `tests/` is the root of a test crate.
        let in_tests = parent.file_name().is_some_and(|n| n == "tests");
        let dir = if matches!(stem, "lib" | "main" | "mod" | "build") || in_tests {
            parent.to_path_buf()
        } else {
            parent.join(stem)
        };
        let mut scanned = scan(file, &source, &dir);
        // A declaration with `#[path]` names a file relative to the declaring file's folder.
        for (module, path) in paths(&source) {
            let wanted = dir.join(format!("{module}.rs"));
            for declared in &mut scanned.declared {
                if declared.file == wanted || declared.file == dir.join(&module).join("mod.rs") {
                    declared.file = parent.join(&path);
                }
            }
        }
        scans.insert(file.clone(), scanned);
    }
    // The predicates a file's declaration puts over it, and its declaring file's, outward.
    let mut declared_by: HashMap<PathBuf, (PathBuf, Vec<String>)> = HashMap::new();
    for (file, scanned) in &scans {
        for d in &scanned.declared {
            declared_by.insert(d.file.clone(), (file.clone(), d.cfgs.clone()));
        }
    }
    let mut tests = Vec::new();
    for (file, scanned) in &scans {
        let mut outer = scanned.inner.clone();
        let mut at = file.clone();
        let mut seen = HashSet::new();
        while let Some((parent, cfgs)) = declared_by.get(&at) {
            if !seen.insert(at.clone()) {
                break;
            }
            outer.extend(cfgs.iter().cloned());
            if let Some(p) = scans.get(parent) {
                outer.extend(p.inner.iter().cloned());
            }
            at = parent.clone();
        }
        for t in &scanned.tests {
            let mut t = t.clone();
            t.cfgs.splice(0..0, outer.iter().cloned());
            tests.push(t);
        }
    }
    tests
}

/// The feature tests that some system would leave out of its log: by name, where each
/// definition stands and the predicates over it.
fn left_out(tests: &[Found], wanted: &HashSet<String>) -> Vec<(String, &'static str, Vec<Found>)> {
    let mut by_name: HashMap<&str, Vec<&Found>> = HashMap::new();
    for t in tests {
        if wanted.contains(&t.name) {
            by_name.entry(&t.name).or_default().push(t);
        }
    }
    let mut out = Vec::new();
    for (name, defs) in by_name {
        for &os in SYSTEMS {
            if !defs.iter().any(|d| d.cfgs.iter().all(|p| holds(p, os))) {
                out.push((
                    name.to_string(),
                    os,
                    defs.iter().map(|d| (*d).clone()).collect(),
                ));
            }
        }
    }
    out.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    out
}

/// The lint itself on made-up files first, so a reader that found nothing couldn't pass,
/// then on the workspace.
#[test]
fn every_feature_test_is_built_on_linux_and_macos() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/mac")).unwrap();
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        r##"
#[cfg(target_os = "macos")]
mod mac;
mod plain;

#[cfg(test)]
mod tests {
    // #[test] fn in_a_comment() {}
    const BRACES: &str = "}}} {";
    const RAW: &str = r#"#[test] fn in_a_string() {}"#;

    #[test]
    #[cfg(target_os = "macos")]
    fn bare_on_mac() {}

    #[test]
    #[cfg_attr(not(target_os = "macos"), ignore = "macOS's")]
    fn wrapped() {
        #[cfg(target_os = "macos")]
        wrapped_on_macos();
    }

    #[cfg(target_os = "macos")]
    fn wrapped_on_macos() { let _ = '}'; }

    #[test]
    #[cfg(unix)]
    fn on_every_unix() {}

    #[cfg(all(unix, not(target_os = "linux")))]
    mod not_linux {
        #[test]
        fn inside_a_module() {}
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn twice() {}

    #[test]
    #[cfg(not(target_os = "linux"))]
    fn twice() {}
}
"##,
    )
    .unwrap();
    std::fs::write(
        root.join("src/mac/mod.rs"),
        "#[test]\nfn in_a_file_for_mac() {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/plain.rs"),
        "#![cfg(target_os = \"linux\")]\n#[test]\nfn in_a_file_for_linux() {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("tests/pty.rs"),
        "#[path = \"pty/more.rs\"]\n#[cfg(target_os = \"macos\")]\nmod more;\n#[test]\nfn plain_pty() {}\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("tests/pty")).unwrap();
    std::fs::write(
        root.join("tests/pty/more.rs"),
        "#[test]\nfn through_a_path() {}\n",
    )
    .unwrap();
    let sample = tests_under(root);
    let names: HashSet<String> = sample.iter().map(|t| t.name.clone()).collect();
    for name in [
        "bare_on_mac",
        "wrapped",
        "on_every_unix",
        "inside_a_module",
        "twice",
        "in_a_file_for_mac",
        "in_a_file_for_linux",
        "plain_pty",
        "through_a_path",
    ] {
        assert!(names.contains(name), "{name} not found in {names:?}");
    }
    assert!(!names.contains("in_a_comment") && !names.contains("in_a_string"));
    assert!(!names.contains("wrapped_on_macos"), "not a test");
    let flagged: Vec<(String, &str)> = left_out(&sample, &names)
        .into_iter()
        .map(|(name, os, _)| (name, os))
        .collect();
    assert_eq!(
        flagged,
        vec![
            ("bare_on_mac".to_string(), "linux"),
            ("in_a_file_for_linux".to_string(), "macos"),
            ("in_a_file_for_mac".to_string(), "linux"),
            ("inside_a_module".to_string(), "linux"),
            ("through_a_path".to_string(), "linux"),
        ],
    );

    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let features: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(workspace.join("harness/features.json")).unwrap(),
    )
    .unwrap();
    let named = |desktop: bool| -> HashSet<String> {
        features
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["passes"].as_bool() == Some(true))
            .filter(|f| (f["where"].as_str() == Some("desktop")) == desktop)
            .filter_map(|f| f["test"].as_str().map(str::to_string))
            .collect()
    };
    let (wanted, desktops) = (named(false), named(true));
    let tests = tests_under(&workspace.join("crates"));
    assert!(
        tests.len() > 1000,
        "only {} tests read: the reader is broken",
        tests.len()
    );
    let mut missing = left_out(&tests, &wanted);
    // Desktop's own, a crate apart: CI's Linux and macOS jobs each want them in their log.
    let desktop = tests_under(&workspace.join("desktop"));
    assert!(
        desktop.len() > 200,
        "only {} Desktop tests read: the reader is broken",
        desktop.len()
    );
    missing.extend(left_out(&desktop, &desktops));
    // Each feature's `where` names the tree its test is in: CI looks for it in that job's log.
    let has = |tests: &[Found], name: &String| tests.iter().any(|t| t.name == *name);
    let mut astray: Vec<&String> = (wanted.iter())
        .filter(|t| !has(&tests, t) && has(&desktop, t))
        .chain((desktops.iter()).filter(|t| !has(&desktop, t) && has(&tests, t)))
        .collect();
    astray.sort();
    assert!(
        astray.is_empty(),
        "harness/features.json: a test in desktop/ needs \"where\": \"desktop\", and no other \
         has it: {astray:?}"
    );
    let report: Vec<String> = missing
        .iter()
        .map(|(name, os, defs)| {
            let at = defs
                .iter()
                .map(|d| {
                    format!(
                        "{}:{} under cfg({})",
                        d.file.strip_prefix(&workspace).unwrap_or(&d.file).display(),
                        d.line,
                        d.cfgs.join(") cfg(")
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!("{name} isn't built on {os}: {at}")
        })
        .collect();
    assert!(
        report.is_empty(),
        "a feature's test must exist on Linux and macOS, ignored where it can't run \
         (#[cfg_attr(not(target_os = \"macos\"), ignore = \"…\")] on a wrapper):\n{}",
        report.join("\n")
    );
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
