//! Roles: small prompt files that start an agent on one job. A role is Markdown, its front
//! matter saying which agent runs it (`agent`) and what it's for in a few words
//! (`description`), and its body the first prompt that agent is given. The side pane's +
//! lists them under ROLES: the project's own in `.cellix/roles`, the person's in
//! `~/.config/cellix/roles`, and Cellix's built in, a name found sooner hiding the same name
//! later. The Agents tab lists them too, saying where each lives, and makes, edits and
//! deletes the ones that are files.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use cellix_agent::context::front_matter;

/// Cellix's own roles, each as the file it would be: its name, and its text. Another is a
/// file under `roles/` and a line here.
const BUILT_IN: &[(&str, &str)] = &[
    ("reviewer", include_str!("../roles/reviewer.md")),
    ("tester", include_str!("../roles/tester.md")),
    (
        "harness-architect",
        include_str!("../roles/harness-architect.md"),
    ),
];

/// Where a role was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Project,
    Person,
    BuiltIn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// What the menu calls it: `name` from its front matter, or its file's name.
    pub name: String,
    /// The agent that runs it, as its front matter names it: a program (`claude`) or what
    /// Cellix calls the agent (`Claude Code`). None for the first agent installed.
    pub agent: Option<String>,
    pub description: String,
    /// What the agent is told first.
    pub prompt: String,
    pub source: Source,
    /// Its file's name without `.md`: a built-in's is the one a copy of it takes.
    pub stem: String,
    /// The file it was read from; None for a built-in, which is the binary's own.
    pub file: Option<PathBuf>,
}

impl Role {
    /// Reads a role from its file's text. `stem` is the file's name without `.md`.
    pub fn parse(stem: &str, text: &str, source: Source) -> Self {
        let front = front_matter(text);
        let field = |key: &str| {
            front
                .iter()
                .find(|(k, v)| k == key && !v.is_empty())
                .map(|(_, v)| v.clone())
        };
        Self {
            name: field("name").unwrap_or_else(|| title(stem)),
            agent: field("agent"),
            description: field("description").unwrap_or_default(),
            prompt: body(text).trim().to_string(),
            source,
            stem: stem.to_string(),
            file: None,
        }
    }

    /// The program of the agent that runs it, among `installed` (the programs of the agents
    /// that are): the one it names, or with none named, the first installed. None when the
    /// one it names isn't one Cellix starts.
    pub fn program(
        &self,
        known: &[(&'static str, &'static str)],
        installed: &[&'static str],
    ) -> Option<&'static str> {
        let Some(wanted) = self.agent.as_deref() else {
            return installed.first().copied();
        };
        let wanted = wanted.trim();
        let same = |a: &str| a.eq_ignore_ascii_case(wanted);
        known
            .iter()
            .find(|(name, program)| {
                same(name) || same(program) || same(name.split(' ').next().unwrap_or(name))
            })
            .map(|(_, program)| *program)
    }
}

/// The text after a role's front matter.
fn body(text: &str) -> &str {
    let Some(rest) = text.trim_start().strip_prefix("---") else {
        return text;
    };
    match rest.split_once("\n---") {
        Some((_, after)) => after.split_once('\n').map_or("", |(_, b)| b),
        None => text,
    }
}

/// A file's name as a role's: words parted by `-` or `_`, the first capitalised.
pub(crate) fn title(stem: &str) -> String {
    let words = stem.replace(['-', '_'], " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

impl Source {
    /// Where a role lives, as its row in the Agents tab says it, quietly.
    pub fn word(self) -> &'static str {
        match self {
            Self::Project => "this project",
            Self::Person => "yours",
            Self::BuiltIn => "built in",
        }
    }
}

/// The project's own roles' folder.
pub fn project_folder(project: &Path) -> PathBuf {
    project.join(".cellix/roles")
}

/// The person's own roles' folder, in their home folder, as tests make one: Cellix finds it
/// beside their settings file (`App::personal_roles`).
#[cfg(test)]
pub fn personal_folder(home: &Path) -> PathBuf {
    home.join(".config/cellix/roles")
}

/// Every role, the project's first, then the person's, then Cellix's own, each set by name.
/// `personal` is the person's roles' folder, or None to leave theirs out, as tests do.
pub fn find(project: &Path, personal: Option<&Path>) -> Vec<Role> {
    let mut roles: Vec<Role> = Vec::new();
    let mut add = |role: Role| {
        if !roles
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(&role.name))
        {
            roles.push(role);
        }
    };
    let mut folders = vec![(project_folder(project), Source::Project)];
    if let Some(personal) = personal {
        folders.push((personal.to_path_buf(), Source::Person));
    }
    for (folder, source) in folders {
        for (stem, text) in files_in(&folder) {
            let file = Some(folder.join(format!("{stem}.md")));
            add(Role {
                file,
                ..Role::parse(&stem, &text, source)
            });
        }
    }
    for (stem, text) in BUILT_IN {
        add(Role::parse(stem, text, Source::BuiltIn));
    }
    roles
}

/// Whether a file is a role: Markdown in a folder named `roles`.
pub fn is_role_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "md")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n == "roles")
}

/// The names of the roles in one folder.
pub fn names_in(folder: &Path) -> Vec<String> {
    let files = files_in(folder).into_iter();
    files
        .map(|(stem, text)| Role::parse(&stem, &text, Source::Person).name)
        .collect()
}

/// A built-in role's text, by its file's name, for a copy of it to start from.
pub fn built_in_text(stem: &str) -> Option<&'static str> {
    BUILT_IN
        .iter()
        .find(|(s, _)| *s == stem)
        .map(|(_, text)| *text)
}

/// A new role's file: an agent to run it, a line to say what it's for, its name, and a first
/// prompt to replace. `agent` None leaves the agent to the first installed.
pub fn template(name: &str, agent: Option<&str>) -> String {
    let agent = agent.map_or_else(String::new, |a| format!("agent: {a}\n"));
    format!(
        "---\n{agent}description: what it does, in a few words\nname: {name}\n---\n\
         Say here what this agent should do as it starts: what to read first, what to change \
         or leave alone, and what to report when it's done.\n"
    )
}

/// Makes `folder`, and with `inside` each folder from that one down to it, refusing a link
/// anywhere on the way: a role written through a `.cellix` linked elsewhere would land
/// outside the project.
pub fn make_folder(folder: &Path, inside: Option<&Path>) -> io::Result<()> {
    let Some(root) = inside else {
        return crate::private::parent(&folder.join("role.md"));
    };
    let below = folder
        .strip_prefix(root)
        .map_err(|_| io::Error::other("the roles' folder isn't in the project"))?;
    let mut at = root.to_path_buf();
    for part in below.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err(io::Error::other("the roles' folder isn't in the project"));
        }
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err(io::Error::other(format!(
                    "{} is a link or a file, not a folder",
                    at.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::create_dir(&at)?,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Writes `text` to `folder/<stem>.md` only where nothing is there: a role there already is
/// someone's, edited or not, and is never written over. True where it was written. A link at
/// that name counts as there, and isn't followed.
pub fn write_missing(folder: &Path, stem: &str, text: &str) -> io::Result<bool> {
    let path = folder.join(format!("{stem}.md"));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path);
    match file {
        Ok(mut file) => {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// Writes a role new to `folder` under the first name free from `base`, `base-2` and on: free
/// as a file and as a role's name, so it hides none in `taken`. `text` is given its name.
pub fn write_new(
    folder: &Path,
    base: &str,
    taken: &[String],
    text: impl Fn(&str) -> String,
) -> io::Result<PathBuf> {
    for n in 1..1000 {
        let stem = if n == 1 {
            base.to_string()
        } else {
            format!("{base}-{n}")
        };
        let name = title(&stem);
        if taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
            continue;
        }
        if write_missing(folder, &stem, &text(&name))? {
            return Ok(folder.join(format!("{stem}.md")));
        }
    }
    Err(io::Error::other("no free name for a new role"))
}

/// The Markdown files in a folder, by name, with their text.
fn files_in(folder: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "md") && p.is_file())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).ok()?;
            Some((stem, text))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENTS: [(&str, &str); 3] = [
        ("Claude Code", "claude"),
        ("Codex", "codex"),
        ("Gemini CLI", "gemini"),
    ];

    #[test]
    fn a_role_is_front_matter_and_a_first_prompt() {
        let text = "---\nagent: codex\ndescription: reads the changes\n---\nReview what changed.\n\nSay what's wrong.\n";
        let role = Role::parse("code-reviewer", text, Source::Project);
        assert_eq!(role.name, "Code reviewer", "named after its file");
        assert_eq!(role.agent.as_deref(), Some("codex"));
        assert_eq!(role.description, "reads the changes");
        assert_eq!(role.prompt, "Review what changed.\n\nSay what's wrong.");
        assert_eq!(role.program(&AGENTS, &["claude", "codex"]), Some("codex"));
        // An agent is named as Cellix calls it too, or not at all: then the first installed.
        let named = Role::parse(
            "x",
            "---\nagent: Gemini CLI\nname: Docs\n---\nGo.",
            Source::Person,
        );
        assert_eq!(named.name, "Docs");
        assert_eq!(named.program(&AGENTS, &["claude"]), Some("gemini"));
        let any = Role::parse("x", "Just go.", Source::Person);
        assert_eq!(any.prompt, "Just go.");
        assert_eq!(any.program(&AGENTS, &["codex", "claude"]), Some("codex"));
        assert_eq!(any.program(&AGENTS, &[]), None);
        let unknown = Role::parse("x", "---\nagent: aider\n---\nGo.", Source::Person);
        assert_eq!(unknown.program(&AGENTS, &["claude"]), None);
    }

    #[test]
    fn the_projects_roles_come_first_and_hide_the_same_name_later() {
        let project = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let ours = project.path().join(".cellix/roles");
        let theirs = home.path().join(".config/cellix/roles");
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(
            ours.join("tester.md"),
            "---\ndescription: ours\n---\nRun make check.",
        )
        .unwrap();
        std::fs::write(ours.join("notes.txt"), "not a role").unwrap();
        std::fs::write(
            theirs.join("planner.md"),
            "---\nagent: claude\n---\nPlan it.",
        )
        .unwrap();
        let roles = find(project.path(), Some(&personal_folder(home.path())));
        let names: Vec<(&str, Source)> =
            roles.iter().map(|r| (r.name.as_str(), r.source)).collect();
        assert_eq!(
            names,
            [
                ("Tester", Source::Project),
                ("Planner", Source::Person),
                ("Reviewer", Source::BuiltIn),
                ("Harness Architect", Source::BuiltIn)
            ]
        );
        assert_eq!(roles[0].prompt, "Run make check.");
        // Without those, Cellix's own.
        let empty = tempfile::tempdir().unwrap();
        let built: Vec<String> = find(empty.path(), None)
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(built, ["Reviewer", "Tester", "Harness Architect"]);
    }

    #[test]
    fn the_built_in_tester_runs_the_tests_and_changes_nothing() {
        let empty = tempfile::tempdir().unwrap();
        let roles = find(empty.path(), None);
        let tester = roles.iter().find(|r| r.name == "Tester").unwrap();
        assert_eq!(tester.source, Source::BuiltIn);
        assert!(!tester.description.is_empty());
        assert!(tester.prompt.contains("test"), "{}", tester.prompt);
        assert!(tester.prompt.contains("Don't change"), "{}", tester.prompt);
    }

    #[test]
    fn the_built_in_reviewer_reads_the_changes_and_leaves_suggestions() {
        let empty = tempfile::tempdir().unwrap();
        let roles = find(empty.path(), None);
        let reviewer = roles.iter().find(|r| r.name == "Reviewer").unwrap();
        assert_eq!(reviewer.description, "reads the changes, leaves comments");
        assert!(reviewer.agent.is_none(), "the first agent installed");
        let prompt = &reviewer.prompt;
        assert!(prompt.starts_with("Review the changes"), "{prompt}");
        assert!(prompt.contains("`git diff HEAD`"), "{prompt}");
        assert!(prompt.contains("read-only"), "{prompt}");
        assert!(
            prompt.contains("cellix suggest <file> <line> <kind>"),
            "{prompt}"
        );
    }
}
