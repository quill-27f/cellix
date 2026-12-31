//! Extract headings on the machine that has the files.
use crate::rendered::Dialect;
pub use cellix_components::outline::current;
pub type Heading = cellix_components::outline::Heading<std::path::PathBuf>;
pub type Outline = cellix_components::outline::Outline<std::path::PathBuf>;

/// A heading's words, without what only the source needs.
fn plain(text: &str) -> String {
    let words: String = text.chars().filter(|c| !"*_`$".contains(*c)).collect();
    words.trim().to_string()
}

/// One-based line for a Markdown fragment, numbering repeated titles from -1.
pub(crate) fn anchor(text: &str, fragment: &str) -> Option<usize> {
    let slug = |words: &str| {
        words
            .trim()
            .trim_end_matches('#')
            .trim_end()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect::<String>()
    };
    let want = slug(&fragment.replace("%20", " "));
    if want.is_empty() {
        return None;
    }
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for heading in markdown(text) {
        let key = slug(&heading.title);
        let count = counts.entry(key.clone()).or_default();
        if (*count == 0 && key == want) || (*count != 0 && format!("{key}-{count}") == want) {
            return Some(heading.line + 1);
        }
        *count += 1;
    }
    None
}

fn markdown(text: &str) -> Vec<Heading> {
    let mut fenced = false;
    let mut found = Vec::new();
    for (line, source) in text.lines().enumerate() {
        let trimmed = source.trim_start();
        if trimmed.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if !fenced && (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            found.push(Heading {
                level: hashes as u8,
                title: plain(&trimmed[hashes..]),
                line,
                file: None,
            });
        }
    }
    found
}

/// `reading` holds the `\\input` files being read in, so one that takes itself in is read once.
fn latex(
    text: &str,
    folder: Option<&std::path::Path>,
    file: Option<&std::path::Path>,
    reading: &mut Vec<std::path::PathBuf>,
    opened: &[crate::editor::Editor],
) -> Vec<Heading> {
    const LEVELS: [(&str, u8); 5] = [
        ("\\chapter", 1),
        ("\\section", 2),
        ("\\subsection", 3),
        ("\\subsubsection", 4),
        ("\\paragraph", 5),
    ];
    let mut found = Vec::new();
    for (line, source) in text.lines().enumerate() {
        let code = cellix_doc::paper::uncommented(source);
        // An input file's headings stand where it's read in, wherever on the line it is, as
        // the paper's numbering and word count read it.
        if let Some(folder) = folder.filter(|_| reading.len() < 16) {
            for (_, name, _) in cellix_doc::paper::inputs(code) {
                let path = cellix_doc::paper::resolve(folder, name);
                let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
                if reading.contains(&canonical) {
                    continue;
                }
                let live = opened.iter().find(|editor| {
                    editor
                        .buffer
                        .path()
                        .is_some_and(|p| p == path || p == canonical)
                });
                if let Some(inner) = live
                    .map(|editor| editor.buffer.text())
                    .or_else(|| std::fs::read_to_string(&path).ok())
                {
                    reading.push(canonical);
                    found.extend(latex(&inner, Some(folder), Some(&path), reading, opened));
                    reading.pop();
                }
            }
        }
        let code = code.trim_start();
        for (command, level) in LEVELS {
            let Some(rest) = code.strip_prefix(command) else {
                continue;
            };
            let rest = rest.strip_prefix('*').unwrap_or(rest);
            let Some(title) = rest.strip_prefix('{') else {
                continue;
            };
            // To the brace that closes it, so a `\\label` after it stays out.
            let mut depth = 0;
            let end = title.char_indices().find(|(_, c)| match c {
                '{' => {
                    depth += 1;
                    false
                }
                '}' if depth == 0 => true,
                '}' => {
                    depth -= 1;
                    false
                }
                _ => false,
            });
            let title = end.map_or(title, |(at, _)| &title[..at]);
            found.push(Heading {
                level,
                title: plain(title),
                line,
                file: file.map(std::path::Path::to_path_buf),
            });
        }
    }
    found
}

/// The headings, with a paper's `\\input` files read from `folder` and their headings in place.
pub fn of_in(text: &str, dialect: Dialect, folder: Option<&std::path::Path>) -> Vec<Heading> {
    with_editors(text, dialect, folder, &[])
}

pub(crate) fn with_editors(
    text: &str,
    dialect: Dialect,
    folder: Option<&std::path::Path>,
    opened: &[crate::editor::Editor],
) -> Vec<Heading> {
    match dialect {
        Dialect::Markdown => markdown(text),
        Dialect::Latex => latex(text, folder, None, &mut Vec::new(), opened),
        Dialect::Data(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_papers_outline_has_its_input_files_and_no_labels() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("method.tex"), "\\section{Method}\n").unwrap();
        let text = "\\section{Introduction}\\label{sec:intro}\n\\input{method}\n\\section{End}\n";
        let found = of_in(text, Dialect::Latex, Some(dir.path()));
        let titles: Vec<&str> = found.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles, ["Introduction", "Method", "End"]);
        assert_eq!(
            found[1].file.as_deref(),
            Some(dir.path().join("method.tex").as_path())
        );
    }

    #[test]
    fn an_outline_follows_inputs_as_the_paper_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("method.tex"), "\\section{Method}\n").unwrap();
        std::fs::write(
            dir.path().join("loop.tex"),
            "\\section{Loop}\n\\input{loop}\n",
        )
        .unwrap();
        let text = "See: \\input method\n\\input{loop}\n% \\input{method}\n";
        let found = of_in(text, Dialect::Latex, Some(dir.path()));
        let titles: Vec<&str> = found.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles, ["Method", "Loop"], "mid-line, unbraced, and once");
    }

    #[test]
    fn markdown_headings_skip_code() {
        let text = "# One\n\n```sh\n# not this\n```\n\n## Two **bold**\n";
        let found = of_in(text, Dialect::Markdown, None);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].title, "Two bold");
        assert_eq!(found[1].level, 2);
        assert_eq!(found[1].line, 6);
    }

    #[test]
    fn a_paper_has_its_sections() {
        let text = "\\section{Intro}\\label{s}\n% \\section{Old}\n\\subsection*{Detail}\n";
        let found = of_in(text, Dialect::Latex, None);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].level, 2);
        assert_eq!(found[1].title, "Detail");
    }

    #[test]
    fn the_caret_is_under_the_last_heading_above_it() {
        let found = of_in("# A\n\ntext\n\n# B\n", Dialect::Markdown, None);
        assert_eq!(current(&found, 2), Some(0));
        assert_eq!(current(&found, 4), Some(1));
    }
}
