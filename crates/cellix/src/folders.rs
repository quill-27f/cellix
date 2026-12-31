//! Finding a folder to open as a workspace: suggestions before anything is typed, and the
//! folders inside a path as it's typed, so it can be walked down with Tab.

use std::path::{Path, PathBuf};

use crate::palette::{Item, Palette};

/// What the row of a folder says about it.
pub const RUNNING: &str = "running";
pub const STOPPED: &str = "stopped";
pub const OPEN_LAST: &str = "open last time";
const BESIDE: &str = "beside this one";
const IN_HOME: &str = "in home";
/// The folder a typed path names, offered first.
pub use cellix_wire::folders::THIS_FOLDER;
/// Enough to choose from without walking anything big.
const MOST: usize = 400;

/// What the folder picker knows, and what it last listed.
pub struct Picker {
    /// The project the picker was opened from.
    root: PathBuf,
    home: Option<PathBuf>,
    /// Before a workspace opens, browse inside the starting folder. There is
    /// no project yet whose siblings should be suggested.
    browsing: bool,
    /// Other projects with work on this machine, and whether it's running or stopped.
    running: Vec<(PathBuf, &'static str)>,
    /// The typed folder whose contents are listed, `None` for the suggestions, and whether
    /// hidden folders are among them.
    listed: Option<(Option<String>, bool)>,
}

impl Picker {
    pub fn new(
        root: PathBuf,
        home: Option<PathBuf>,
        running: Vec<(PathBuf, &'static str)>,
    ) -> Self {
        Self {
            root,
            home,
            browsing: false,
            running,
            listed: None,
        }
    }

    pub fn browsing(root: PathBuf, home: Option<PathBuf>, sessions: Vec<(String, String)>) -> Self {
        let running = sessions
            .into_iter()
            .map(|(folder, _)| (PathBuf::from(folder), RUNNING))
            .collect();
        Self {
            browsing: true,
            ..Self::new(root, home, running)
        }
    }

    pub fn palette(mut self) -> Palette {
        let items = self.items_for("").unwrap_or_default();
        let mut palette = Palette::asking(items, cellix_components::palette::FOLDERS_HINT);
        palette.folders = Some(Box::new(self));
        palette
    }

    /// The rows for what's typed, or `None` when those listed already fit it and only need
    /// filtering. A path lists the folders in it; anything else, the suggestions.
    pub fn items_for(&mut self, query: &str) -> Option<Vec<Item>> {
        let folder = typed_folder(query);
        let hidden = folder
            .as_ref()
            .is_some_and(|typed| query[typed.len().min(query.len())..].starts_with('.'));
        let key = (folder.clone(), hidden);
        if self.listed.as_ref() == Some(&key) {
            return None;
        }
        self.listed = Some(key);
        Some(match folder {
            Some(typed) => self.inside(&typed, query),
            None => self.suggestions(),
        })
    }

    /// The folder a typed path means: from home with `~`, from the project with `./` and
    /// `../`, as itself when absolute, and otherwise from beside the project, where sibling
    /// projects are, or else inside it.
    pub fn resolve(&self, typed: &str) -> Option<PathBuf> {
        let typed = typed.trim();
        if typed.is_empty() {
            return None;
        }
        let path = if typed == "~" {
            self.home.clone()?
        } else if let Some(rest) = typed.strip_prefix("~/") {
            self.home.as_ref()?.join(rest)
        } else if Path::new(typed).is_absolute() {
            PathBuf::from(typed)
        } else if self.browsing || typed.starts_with("./") || typed.starts_with("../") {
            self.root.join(typed)
        } else {
            let beside = self.root.parent().map(|p| p.join(typed));
            beside
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| self.root.join(typed))
        };
        dunce::canonicalize(path).ok().filter(|p| p.is_dir())
    }

    /// The folders in what's typed so far, each written as it would be typed, so the query
    /// still matches it. The folder itself comes first.
    fn inside(&self, typed: &str, query: &str) -> Vec<Item> {
        let Some(folder) = self.resolve(typed) else {
            return Vec::new();
        };
        let hidden = query
            .get(typed.len()..)
            .is_some_and(|rest| rest.starts_with('.'));
        let mut items = vec![Item::Folder(
            folder.clone(),
            // As typed, slash and all, so what's typed still matches it.
            typed.to_string(),
            THIS_FOLDER,
        )];
        for name in subfolders(&folder, hidden) {
            items.push(Item::Folder(
                folder.join(&name),
                format!("{typed}{name}"),
                "",
            ));
        }
        items
    }

    /// Before anything is typed: other projects with work running, the folders beside this
    /// project, and those in home, each group apart.
    fn suggestions(&self) -> Vec<Item> {
        let mut seen = vec![self.root.clone()];
        let mut items = Vec::new();
        for (path, note) in &self.running {
            if !seen.contains(path) {
                items.push(Item::Folder(path.clone(), self.written(path), note));
                seen.push(path.clone());
            }
        }
        let groups = if self.browsing {
            vec![(Some(self.root.as_path()), "")]
        } else {
            vec![
                (self.root.parent(), BESIDE),
                (self.home.as_deref(), IN_HOME),
            ]
        };
        for (folder, note) in groups {
            let Some(folder) = folder else { continue };
            let fresh: Vec<PathBuf> = subfolders(folder, false)
                .into_iter()
                .map(|name| folder.join(name))
                .filter(|path| !seen.contains(path))
                .collect();
            if fresh.is_empty() {
                continue;
            }
            if !items.is_empty() {
                items.push(Item::Gap);
            }
            for path in fresh {
                if items.len() >= MOST {
                    break;
                }
                items.push(Item::Folder(path.clone(), self.written(&path), note));
                seen.push(path);
            }
        }
        items
    }

    /// A path as a person would type it: from home with `~`.
    fn written(&self, path: &Path) -> String {
        match self
            .home
            .as_ref()
            .and_then(|home| path.strip_prefix(home).ok())
        {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            // With `/` between folders, as it's typed after `~`, on Windows too.
            Some(rest) => {
                let parts: Vec<String> = rest
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect();
                format!("~/{}", parts.join("/"))
            }
            None => path.display().to_string(),
        }
    }
}

/// What one state window's folder finder lists. The paths stay here, and a pick names a row
/// of the last search.
#[derive(Default)]
pub(crate) struct Finder {
    search: u64,
    palette: Option<Box<Palette>>,
}

impl std::fmt::Debug for Finder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("Finder");
        shown.field("search", &self.search).finish_non_exhaustive()
    }
}

impl Finder {
    /// Gives the list of a search, or the folder picked.
    pub(crate) fn press(
        &mut self,
        serial: u64,
        press: cellix_wire::folders::Press,
        open: impl FnOnce() -> Palette,
    ) -> Result<Result<cellix_wire::folders::List, Chosen>, String> {
        use cellix_wire::folders::{List, Press};
        match press {
            Press::Search {
                fresh,
                text,
                starts,
            } => {
                if fresh {
                    self.palette = None;
                }
                let palette = self.palette.get_or_insert_with(|| Box::new(open()));
                let (rows, selected) = palette.list_folders(&text, starts);
                self.search = serial;
                Ok(Ok(List {
                    search: serial,
                    rows,
                    selected,
                }))
            }
            Press::Pick { search, row } => {
                let mut palette = (self.palette.take())
                    .filter(|_| search == self.search)
                    .ok_or("Look for the folder again")?;
                Chosen::open(palette.listed_folder(row)?).map(Err)
            }
            Press::Unknown => Err("Not something this server does".into()),
        }
    }
}

/// The folder to open, with the optional survey and the result of git init.
pub struct Chosen {
    pub path: PathBuf,
    pub survey: bool,
    pub note: Option<String>,
}

impl Chosen {
    pub fn open(item: Item) -> Result<Self, String> {
        let (path, survey, note) = match item {
            Item::Folder(path, ..) => (path, false, None),
            Item::NewFolder(path, written, making) => {
                if let Making::Cant(why) = making {
                    return Err(format!("Can't create {written}: {why}"));
                }
                let (git, harness) = match making {
                    Making::Make { git, harness } => (git, harness),
                    Making::Cant(_) => unreachable!("returned above"),
                };
                let note = make(&path, git)?;
                (path, harness, note)
            }
            _ => return Err("Choose a folder".into()),
        };
        let path = dunce::canonicalize(&path)
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| format!("Workspace folder is unavailable: {}", path.display()))?;
        Ok(Self { path, survey, note })
    }

    /// What it asks of the client's workspaces, and what to say of it.
    pub(crate) fn request(self) -> (crate::app::WorkspaceRequest, Option<String>) {
        use crate::app::WorkspaceRequest;
        let request = if self.survey {
            WorkspaceRequest::SetupHarness(self.path)
        } else {
            WorkspaceRequest::Open(self.path)
        };
        (request, self.note)
    }
}

impl Palette {
    /// A folder typed out in full opens even when it isn't listed.
    pub fn folder_item(&self) -> Result<Item, String> {
        if let Some(item) = self.current() {
            return Ok(item.clone());
        }
        let typed = self.query.trim();
        self.folders
            .as_ref()
            .and_then(|p| p.resolve(typed))
            .map(|path| Item::Folder(path, typed.to_owned(), THIS_FOLDER))
            .ok_or_else(|| {
                format!("There's no folder at {typed}. A path, as ~/{typed}, offers to create it")
            })
    }
}

/// How many folders in a row a typed path may make: the one it names and two over it. More
/// is more likely a slip in the path than a plan.
const MOST_MADE: usize = 3;

/// A choice under the offer to make a folder, ticked or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewOption {
    /// Start a git repository in the new folder.
    Git,
    /// Open the project harness's questions in it.
    Harness,
}

impl NewOption {
    /// What it's called, with what it does after it.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Git => cellix_components::palette::START_GIT,
            Self::Harness => cellix_components::palette::START_HARNESS,
        }
    }
}

/// What a typed path that names no folder yet offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Making {
    /// Make it and open it, with a git repository started in it when `git` is ticked and
    /// the project harness's questions brought up there when `harness` is.
    Make { git: bool, harness: bool },
    /// Why it can't be made, said plainly.
    Cant(String),
}

impl Picker {
    /// For a typed path that names no folder: the rows that make it and open it, or the
    /// row that says why it can't be. Nothing for a bare name, which is a search, or for a
    /// folder that's there, which its own row opens.
    pub fn offers(&self, query: &str, (git, harness): (bool, bool)) -> Vec<Item> {
        let typed = query.trim();
        if !(typed.contains('/') || typed == "~") {
            return Vec::new();
        }
        let shown = typed.trim_end_matches('/');
        let Some(path) = self.target(typed) else {
            return Vec::new();
        };
        if path.is_dir() {
            return Vec::new();
        }
        let row = |making| Item::NewFolder(path.clone(), shown.to_string(), making);
        match self.cant_make(&path, shown) {
            Some(why) => vec![row(Making::Cant(why))],
            None => vec![
                row(Making::Make { git, harness }),
                Item::Note(format!("Makes {}", path.display())),
                Item::NewOption(NewOption::Git, git),
                Item::NewOption(NewOption::Harness, harness),
            ],
        }
    }

    /// The path a typed one means, as `resolve` reads it, worked out without asking whether
    /// it's there: `..` steps up, `.` stays.
    fn target(&self, typed: &str) -> Option<PathBuf> {
        let path = if typed == "~" {
            self.home.clone()?
        } else if let Some(rest) = typed.strip_prefix("~/") {
            self.home.as_ref()?.join(rest)
        } else if Path::new(typed).is_absolute() {
            PathBuf::from(typed)
        } else if self.browsing || typed.starts_with("./") || typed.starts_with("../") {
            self.root.join(typed)
        } else {
            self.root.parent().unwrap_or(&self.root).join(typed)
        };
        let mut plain = PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    plain.pop();
                }
                other => plain.push(other),
            }
        }
        Some(plain)
    }

    /// Why `path` can't be made, if it can't, as it follows "Can't create …:": a file where
    /// it or a folder over it would be, a name no folder can have, too many folders missing,
    /// or a folder over it that can't be written in.
    fn cant_make(&self, path: &Path, shown: &str) -> Option<String> {
        if path.exists() || path.is_symlink() {
            return Some("a file is there".to_string());
        }
        let mut missing = Vec::new();
        let mut over = path;
        while !over.exists() {
            let name = over.file_name()?.to_string_lossy().into_owned();
            missing.push(name);
            over = over.parent()?;
        }
        // The folder over it as it was typed, where that can be told, rather than its whole path.
        let parts: Vec<&str> = shown.split('/').collect();
        let kept = parts.len().saturating_sub(missing.len());
        let written = match &parts[..kept] {
            [] => self.written(over),
            [""] => "/".to_string(),
            typed
                if !parts[kept..]
                    .iter()
                    .any(|p| p.is_empty() || *p == "." || *p == "..") =>
            {
                typed.join("/")
            }
            _ => self.written(over),
        };
        if !over.is_dir() {
            return Some(format!("{written} is a file"));
        }
        if let Some(why) = missing.iter().rev().find_map(|name| bad_name(name)) {
            return Some(why);
        }
        if missing.len() > MOST_MADE {
            let count = missing.len();
            return Some(format!(
                "{count} folders are missing, and {MOST_MADE} are the most made at once"
            ));
        }
        if !writable(over) {
            return Some(format!("you can't write in {written}"));
        }
        None
    }
}

/// Why a folder can't be called `name`, if it can't: a letter that a file system or the
/// tools on it refuse, or more than a name may hold.
fn bad_name(name: &str) -> Option<String> {
    if let Some(letter) = name.chars().find(|c| c.is_control()) {
        let code = u32::from(letter);
        return Some(format!("a folder's name can't hold U+{code:04X}"));
    }
    if let Some(letter) = name.chars().find(|c| "<>:\"|?*\\".contains(*c)) {
        return Some(format!(
            "a folder's name can't hold \u{201c}{letter}\u{201d}"
        ));
    }
    if name.len() > 255 {
        return Some("a folder's name can't be over 255 bytes".to_string());
    }
    if name.ends_with(' ') {
        return Some("a folder's name can't end in a space".to_string());
    }
    None
}

/// Whether this process may make folders in `folder`.
#[cfg(unix)]
fn writable(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a valid string ending in a nul, alive for the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

#[cfg(not(unix))]
fn writable(folder: &Path) -> bool {
    std::fs::metadata(folder).is_ok_and(|m| !m.permissions().readonly())
}

/// Makes `path` and the folders over it that aren't there, and starts a git repository in
/// it when asked. Says plainly what went wrong when the folder couldn't be made, and, when it
/// was but the repository wasn't, says that beside it.
pub fn make(path: &Path, git: bool) -> Result<Option<String>, String> {
    // If a folder appeared after the offer, let the user choose the existing project
    // explicitly before we initialise a repository or start its survey.
    let parent = path
        .parent()
        .ok_or_else(|| "Choose a new folder name".to_string())?;
    std::fs::create_dir_all(parent)
        .and_then(|()| std::fs::create_dir(path))
        .map_err(|e| format!("Couldn't create {}: {}", path.display(), plain_error(&e)))?;
    if !git {
        return Ok(None);
    }
    let started = std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(path)
        .output();
    Ok(match started {
        Ok(out) if out.status.success() => None,
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Some(format!("Created the folder, but git init said: {said}"))
        }
        Err(e) => Some(format!(
            "Created the folder, but couldn't run git: {}",
            plain_error(&e)
        )),
    })
}

fn plain_error(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        std::io::ErrorKind::AlreadyExists => "something is already there".to_string(),
        _ => error.to_string(),
    }
}

/// The folder part of what's typed, up to and including its last slash, when it's a path:
/// `~/src/ap` gives `~/src/`. A bare name is a search, and gives `None`.
fn typed_folder(query: &str) -> Option<String> {
    if query == "~" {
        return Some("~/".to_string());
    }
    let pathlike = query.contains('/');
    if !pathlike {
        return None;
    }
    let end = query.rfind('/')? + 1;
    Some(query[..end].to_string())
}

/// The folders directly in `folder`, by name, sorted, leaving out hidden ones unless asked.
fn subfolders(folder: &Path, hidden: bool) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| hidden || !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.truncate(MOST);
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn labels(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                Item::Folder(_, label, "") => label.clone(),
                Item::Folder(_, label, note) => format!("{label} ({note})"),
                Item::Gap => "--".to_string(),
                _ => "?".to_string(),
            })
            .collect()
    }

    /// A path to no folder offers to make it, worked out as `resolve` reads paths; a bare
    /// name, a folder that's there, and nothing typed offer nothing.
    #[test]
    fn a_path_to_no_folder_offers_to_make_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(dir.path()).unwrap();
        fs::create_dir_all(home.join("src/cellix")).unwrap();
        let picker = Picker::new(home.join("src/cellix"), Some(home.clone()), Vec::new());
        let made = |query: &str| -> Vec<(PathBuf, String, Making)> {
            (picker.offers(query, (false, false)).into_iter())
                .filter_map(|item| match item {
                    Item::NewFolder(path, written, making) => Some((path, written, making)),
                    _ => None,
                })
                .collect()
        };
        let offered = made("~/src/new/");
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].0, home.join("src/new"));
        assert_eq!(offered[0].1, "~/src/new");
        assert_eq!(
            offered[0].2,
            Making::Make {
                git: false,
                harness: false
            }
        );
        assert_eq!(made("../sibling")[0].0, home.join("src/sibling"));
        assert_eq!(
            made("./inner/../deeper")[0].0,
            home.join("src/cellix/deeper")
        );
        assert_eq!(
            made("nested/one")[0].0,
            home.join("src/nested/one"),
            "beside it"
        );
        for nothing in ["", "newproj", "~", "~/src", "~/src/cellix/"] {
            assert!(made(nothing).is_empty(), "{nothing:?}");
        }
        fs::write(home.join("src/file.txt"), "").unwrap();
        assert_eq!(
            made("~/src/file.txt/x")[0].2,
            Making::Cant("~/src/file.txt is a file".to_string())
        );
        assert_eq!(
            made("~/src/a\tb")[0].2,
            Making::Cant("a folder's name can't hold U+0009".to_string())
        );
    }

    #[test]
    fn a_typed_path_lists_the_folders_in_it_and_bare_names_search() {
        assert_eq!(typed_folder("api"), None);
        assert_eq!(typed_folder("~"), Some("~/".to_string()));
        assert_eq!(typed_folder("~/src/ap"), Some("~/src/".to_string()));
        assert_eq!(typed_folder("/srv/"), Some("/srv/".to_string()));
        assert_eq!(typed_folder("../"), Some("../".to_string()));
    }

    #[test]
    fn suggestions_then_folders_inside_what_is_typed() {
        let dir = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(dir.path()).unwrap();
        let src = home.join("src");
        for folder in [
            "src/cellix",
            "src/api-server/crates",
            "src/infra",
            "notes",
            ".cache",
        ] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        let running = vec![(src.join("infra"), RUNNING)];
        let mut picker = Picker::new(src.join("cellix"), Some(home.clone()), running);

        // Nothing typed: what's running, then what's beside this project, then home, and
        // never this project itself or anything hidden.
        let items = picker.items_for("").unwrap();
        assert_eq!(
            labels(&items),
            [
                "~/src/infra (running)",
                "--",
                "~/src/api-server (beside this one)",
                "--",
                "~/notes (in home)",
                "~/src (in home)",
            ]
        );
        // A name filters the same list, so it isn't listed again.
        assert!(picker.items_for("api").is_none());

        // A path lists what's in it, written as typed, after the folder itself.
        let items = picker.items_for("~/src/").unwrap();
        assert_eq!(
            labels(&items),
            [
                "~/src/ (this folder)",
                "~/src/api-server",
                "~/src/cellix",
                "~/src/infra"
            ]
        );
        assert!(picker.items_for("~/src/ap").is_none(), "only filtered");
        let items = picker.items_for("~/src/api-server/").unwrap();
        assert_eq!(
            labels(&items),
            ["~/src/api-server/ (this folder)", "~/src/api-server/crates"]
        );
        // Relative paths start from the project; a missing folder lists nothing.
        let items = picker.items_for("../").unwrap();
        assert!(
            labels(&items).contains(&"../infra".to_string()),
            "{:?}",
            labels(&items)
        );
        assert!(picker.items_for("~/nowhere/").unwrap().is_empty());
        // Hidden folders only when asked for.
        let items = picker.items_for("~/.").unwrap();
        assert!(labels(&items).contains(&"~/.cache".to_string()));
    }
}
