use crate::pattern::{Options, char_ranges};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

/// One visible row of the file tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
    /// Named by `.gitignore`, or inside a folder that is: shown dimmed, and left out of
    /// Quick Open and search.
    pub ignored: bool,
}

/// One line containing a project search hit. Lines count from zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub path: PathBuf,
    pub line: usize,
    /// Char offset of the hit within `text`.
    pub column: usize,
    /// Chars the hit covers, or none for a place found some other way.
    pub len: usize,
    pub text: String,
}

/// Search stops here, because results past this help nobody and cost memory.
const MAX_MATCHES: usize = 5000;
/// Larger files are skipped: they're rarely source, and reading them stalls a search.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// The root folder and which of its directories are expanded.
#[derive(Clone, Debug)]
pub struct Workspace {
    root: PathBuf,
    expanded: BTreeSet<PathBuf>,
}

/// Whether two paths lead to one file now, by the file itself: a hard link's name differs, and
/// its path however it's written out, but a write to it is a write to the other.
pub fn one_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| fs::metadata(path).map(|m| (m.dev(), m.ino()));
        matches!((id(a), id(b)), (Ok(a), Ok(b)) if a == b)
    }
    #[cfg(not(unix))]
    {
        same_file::is_same_file(a, b).unwrap_or(false)
    }
}

/// What a Replace All did: files changed, and files holding the words that it left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Replaced {
    pub changed: usize,
    pub pdfs: usize,
    pub read_only: usize,
}

impl Workspace {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            expanded: BTreeSet::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
    }

    pub fn expand(&mut self, dir: &Path) {
        self.expanded.insert(dir.to_path_buf());
    }

    /// The folders open in the tree, which a look at the disk that started before one was
    /// opened or closed didn't see.
    pub fn expanded(&self) -> &BTreeSet<PathBuf> {
        &self.expanded
    }

    /// Visible rows: directories first, then files. Hidden and ignored files show, as in
    /// VS Code, because agents often work in them, with ignored ones marked so they can be
    /// dimmed. Only `.git` stays out, and what LaTeX leaves beside a paper.
    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        self.collect(&self.root, 0, false, &mut out);
        out
    }

    /// The names in one folder, as the tree lists them: folders first, then files, each by
    /// name, marked ignored as the tree marks them. `ignored` says the folder is itself
    /// ignored, or inside one. Nothing under it is listed.
    pub fn children(&self, dir: &Path, ignored: bool) -> Vec<Entry> {
        (self.listing(dir, ignored).into_iter())
            .map(|(path, is_dir, ignored)| Entry {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                expanded: is_dir && self.expanded.contains(&path),
                path,
                depth: 0,
                is_dir,
                ignored,
            })
            .collect()
    }

    /// A folder's names as paths, whether each is a folder and whether it is ignored.
    fn listing(&self, dir: &Path, ignored: bool) -> Vec<(PathBuf, bool, bool)> {
        // What a search would walk into here. Inside an ignored folder, nothing is.
        let kept: BTreeSet<PathBuf> = if ignored {
            BTreeSet::new()
        } else {
            files_walk(dir)
                .max_depth(Some(1))
                .build()
                .flatten()
                .filter(|e| e.depth() == 1)
                .map(ignore::DirEntry::into_path)
                .collect()
        };
        let mut children: Vec<(PathBuf, bool)> = WalkBuilder::new(dir)
            .max_depth(Some(1))
            .standard_filters(false)
            .filter_entry(|e| e.file_name() != ".git" && e.file_name() != ".DS_Store")
            .build()
            .flatten()
            .filter(|e| e.depth() == 1)
            .map(|e| {
                let is_dir = e.file_type().is_some_and(|t| t.is_dir());
                (e.into_path(), is_dir)
            })
            .collect();
        children.retain(|(path, is_dir)| *is_dir || !is_build_leftover(path));
        children.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.file_name().cmp(&b.0.file_name()))
        });
        (children.into_iter())
            .map(|(path, is_dir)| {
                let ignored = !kept.contains(&path);
                (path, is_dir, ignored)
            })
            .collect()
    }

    fn collect(&self, dir: &Path, depth: usize, ignored: bool, out: &mut Vec<Entry>) {
        for (path, is_dir, ignored) in self.listing(dir, ignored) {
            let expanded = is_dir && self.expanded.contains(&path);
            out.push(Entry {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: path.clone(),
                depth,
                is_dir,
                expanded,
                ignored,
            });
            if expanded {
                self.collect(&path, depth + 1, ignored, out);
            }
        }
    }

    /// All files under the root, for quick open and project search.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        walk_files(&self.root, |path| {
            files.push(path);
            true
        });
        files
    }

    /// Every place `query` matches, in path order, one for each match on a line. Binary files
    /// are skipped.
    pub fn search(&self, query: &str, options: Options) -> Vec<Match> {
        self.search_bounded(query, options, usize::MAX).0
    }

    /// Bound the answer while reading it. A single long line can otherwise
    /// be copied thousands of times before the caller can impose a limit.
    pub fn search_bounded(
        &self,
        query: &str,
        options: Options,
        mut room: usize,
    ) -> (Vec<Match>, bool) {
        let mut files = self.files();
        files.sort();
        let mut found = Vec::new();
        let Ok(matcher) = options.matcher(query) else {
            return (found, false);
        };
        for path in files {
            if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE_BYTES) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            for (line, content) in text.lines().enumerate() {
                for (start, end) in char_ranges(&matcher, content, MAX_MATCHES) {
                    let cost = path.as_os_str().len() + content.len() + 96;
                    if cost > room {
                        return (found, true);
                    }
                    room -= cost;
                    found.push(Match {
                        path: path.clone(),
                        line,
                        column: start,
                        len: end - start,
                        text: content.to_string(),
                    });
                    if found.len() >= MAX_MATCHES {
                        return (found, true);
                    }
                }
            }
        }
        (found, false)
    }

    /// Replaces `query` in every file except `skip`, and says how many changed. A PDF, by its
    /// name or by how it starts, is left: it keeps the places of its own parts, which other
    /// words would move. So is a page in `read_only`.
    pub fn replace_all(
        &self,
        query: &str,
        with: &str,
        options: Options,
        skip: &[PathBuf],
        read_only: &[PathBuf],
    ) -> io::Result<Replaced> {
        let mut done = Replaced::default();
        let Ok(matcher) = options.matcher(query) else {
            return Ok(done);
        };
        for path in self.files() {
            if skip.contains(&path) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if !matcher.is_match(&text) {
                continue;
            }
            let named = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
            if named || text.starts_with("%PDF-") {
                done.pdfs += 1;
            } else if read_only.iter().any(|page| one_file(page, &path)) {
                done.read_only += 1;
            } else {
                fs::write(&path, options.replace_all(&matcher, &text, with))?;
                done.changed += 1;
            }
        }
        Ok(done)
    }

    pub fn create_file(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(drop)
    }

    pub fn create_dir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    pub fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if to.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "target already exists",
            ));
        }
        fs::rename(from, to)
    }

    /// Deletes a file or a whole directory. Refuses anything outside the root.
    pub fn delete(&self, path: &Path) -> io::Result<()> {
        if !path.starts_with(&self.root) || path == self.root {
            return Err(io::Error::other("refusing to delete outside the workspace"));
        }
        if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    }
}

/// What a LaTeX build writes beside the paper it built: no one opens these.
const LEFTOVERS: [&str; 13] = [
    ".aux",
    ".log",
    ".out",
    ".toc",
    ".bbl",
    ".blg",
    ".fls",
    ".fdb_latexmk",
    ".synctex.gz",
    ".lof",
    ".lot",
    ".nav",
    ".snm",
];

/// Whether this is one of those, with its paper beside it.
fn is_build_leftover(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    LEFTOVERS.iter().any(|ending| {
        name.strip_suffix(ending)
            .is_some_and(|stem| path.with_file_name(format!("{stem}.tex")).exists())
    })
}

/// Hands each file under `root` to `each` as the walk finds it, until `each` says stop. Hidden
/// files count and what `.gitignore` names doesn't, as in VS Code's Quick Open. A big tree can
/// take a long time, so whoever shows the files can start before the walk ends.
pub fn walk_files(root: &Path, mut each: impl FnMut(PathBuf) -> bool) {
    // Each folder in name order, so the list reads the same every time.
    let walk = files_walk(root).sort_by_file_name(|a, b| a.cmp(b)).build();
    for entry in walk.flatten() {
        if entry.file_type().is_some_and(|t| t.is_file()) && !each(entry.into_path()) {
            return;
        }
    }
}

/// A walk that keeps what Quick Open and search look in: hidden files, but not `.git` or
/// what `.gitignore` names, in a git repository or not.
fn files_walk(root: &Path) -> WalkBuilder {
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git");
    walk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_files_show_in_the_tree_marked_and_stay_out_of_search() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("target/debug/out.rs"), "needle\n").unwrap();
        fs::write(root.join("src/main.rs"), "needle\n").unwrap();
        fs::write(root.join("build.log"), "needle\n").unwrap();
        fs::write(root.join(".env"), "needle\n").unwrap();
        let mut workspace = Workspace::new(root.to_path_buf());
        workspace.expand(&root.join("target"));
        workspace.expand(&root.join("target/debug"));
        let marks: Vec<(String, bool)> = workspace
            .entries()
            .into_iter()
            .map(|e| (e.name, e.ignored))
            .collect();
        let marked = |name: &str| marks.iter().find(|(n, _)| n == name).map(|(_, i)| *i);
        // Still listed, as in VS Code, but marked, and everything inside an ignored folder too.
        assert_eq!(marked("target"), Some(true), "{marks:?}");
        assert_eq!(marked("debug"), Some(true), "{marks:?}");
        assert_eq!(marked("out.rs"), Some(true), "{marks:?}");
        assert_eq!(marked("build.log"), Some(true), "{marks:?}");
        assert_eq!(marked("src"), Some(false), "{marks:?}");
        assert_eq!(
            marked(".env"),
            Some(false),
            "hidden isn't ignored: {marks:?}"
        );
        assert_eq!(marked(".gitignore"), Some(false), "{marks:?}");

        // What's dimmed is what search leaves out.
        let mut files: Vec<String> = workspace
            .files()
            .iter()
            .map(|p| {
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        files.sort();
        assert_eq!(files, [".env", ".gitignore", "src/main.rs"]);
        let found: Vec<PathBuf> = workspace
            .search("needle", Options::default())
            .into_iter()
            .map(|m| m.path)
            .collect();
        assert_eq!(found, [root.join(".env"), root.join("src/main.rs")]);
    }

    #[test]
    fn a_papers_build_files_stay_out_of_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "paper.tex",
            "paper.aux",
            "paper.synctex.gz",
            "paper.pdf",
            "notes.log",
        ] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        let workspace = Workspace::new(dir.path().to_path_buf());
        let names: Vec<String> = workspace.entries().into_iter().map(|e| e.name).collect();
        assert_eq!(
            names,
            ["notes.log", "paper.pdf", "paper.tex"],
            "a log with no paper stays"
        );
    }

    #[test]
    fn a_project_search_lists_every_match_and_replaces_with_its_options() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "foo Foo food\n").unwrap();
        let workspace = Workspace::new(dir.path().to_path_buf());
        let found = workspace.search("foo", Options::default());
        assert_eq!(found.len(), 3, "each match on the line");
        assert_eq!((found[1].column, found[1].len), (4, 3));
        let whole = Options {
            whole: true,
            case: true,
            ..Options::default()
        };
        assert_eq!(workspace.search("foo", whole).len(), 1);
        let done = workspace.replace_all("foo", "bar", whole, &[], &[]);
        assert_eq!(done.unwrap().changed, 1);
        let text = fs::read_to_string(dir.path().join("a.txt")).unwrap();
        assert_eq!(text, "bar Foo food\n");
    }
}
