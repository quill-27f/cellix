//! Agent Context's reading: what an agent works from in this project, read away from the
//! screen, and the file each of its rows stands for. `cellix_components::context` draws it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{SystemTime, UNIX_EPOCH};

use cellix_agent::context::{
    Agent, Check, Context, Homes, Item, ItemKind, Session, checks, claude_project_dir, discover,
    read_session,
};
use cellix_components::context::View;
pub use cellix_components::context::{Hit, ago};
pub(crate) use cellix_components::measures::{elide, elide_in};
use cellix_render::{CellMeasure, Grid, Measure, Rect};
use cellix_wire::context::{self as wire, LETTERS, MOST, Page, Row};

use crate::theme::Theme;

/// Everything read for one agent, away from the screen.
struct Read {
    agent: Agent,
    project: PathBuf,
    context: Context,
    checks: Vec<Check>,
    session: Option<Session>,
    /// Files the session read that changed since, found with the rest.
    stale: HashSet<PathBuf>,
    /// When the session last wrote its transcript.
    age: Option<SystemTime>,
}

pub struct ContextPanel {
    pub agent: Agent,
    pub view: View,
    context: Context,
    checks: Vec<Check>,
    /// The files the session read, by their rows.
    files: Vec<PathBuf>,
    reading: Option<Receiver<Read>>,
    /// How wide text is drawn, so checks wrap and details sit where the words end.
    measure: Rc<dyn Measure>,
    /// The file last opened from the panel, whose row stays marked.
    pub selected: Option<PathBuf>,
    /// The transcript of the Claude Code session running in the dock, when it's known; else
    /// the newest one written for this project is read.
    pub session_file: Option<PathBuf>,
    /// Where each agent keeps its settings. Tests point these at fixtures.
    pub homes: Homes,
    /// Whether anything has been read yet.
    pub loaded: bool,
    serial: u64,
}

impl std::fmt::Debug for ContextPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextPanel")
            .field("agent", &self.agent)
            .field("loaded", &self.loaded)
            .finish_non_exhaustive()
    }
}

impl Default for ContextPanel {
    fn default() -> Self {
        Self::new(Homes::from_env())
    }
}

/// The newest transcript Claude Code wrote for `project`, and when.
fn latest_transcript(homes: &Homes, project: &Path) -> Option<(PathBuf, SystemTime)> {
    let dir = claude_project_dir(homes.claude.as_ref()?, project);
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max()
        .map(|(when, path)| (path, when))
}

impl ContextPanel {
    pub fn new(homes: Homes) -> Self {
        let mut panel = Self {
            agent: Agent::Claude,
            view: View::default(),
            context: Context::default(),
            checks: Vec::new(),
            files: Vec::new(),
            reading: None,
            measure: Rc::new(CellMeasure),
            selected: None,
            session_file: None,
            homes,
            loaded: false,
            serial: 0,
        };
        panel.clear();
        panel
    }

    pub fn set_measure(&mut self, measure: Rc<dyn Measure>) {
        self.measure = measure;
    }

    /// Reads it all again, away from the screen.
    pub fn refresh(&mut self, project: &Path) {
        let (agent, homes, project) = (self.agent, self.homes.clone(), project.to_path_buf());
        let chosen = self.session_file.clone().filter(|p| p.is_file());
        let (done, reading) = crate::wake::channel();
        std::thread::spawn(move || {
            let context = discover(agent, &project, &homes);
            let checks = checks(agent, &project, &context);
            let chosen = chosen.and_then(|path| {
                let when = std::fs::metadata(&path).ok()?.modified().ok()?;
                Some((path, when))
            });
            let found = (agent == Agent::Claude)
                .then(|| chosen.or_else(|| latest_transcript(&homes, &project)));
            let (session, age) = match found.flatten() {
                Some((path, when)) => (read_session(&path).ok(), Some(when)),
                None => (None, None),
            };
            let stale = session.as_ref().map_or_else(HashSet::new, |s| {
                s.stale().into_iter().map(|f| f.path.clone()).collect()
            });
            let _ = done.send(Read {
                agent,
                project,
                context,
                checks,
                session,
                stale,
                age,
            });
        });
        self.reading = Some(reading);
    }

    /// Takes in what was read. Returns true if it changed anything.
    pub fn poll(&mut self) -> bool {
        let Some(read) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) else {
            return false;
        };
        self.reading = None;
        if read.agent != self.agent {
            return false;
        }
        self.serial += 1;
        self.view.take(page_of(&read, self.serial));
        self.files = (read.session.into_iter())
            .flat_map(|s| s.files)
            .map(|f| f.path)
            .collect();
        self.context = read.context;
        self.checks = read.checks;
        self.loaded = true;
        true
    }

    /// Nothing read yet for the agent shown.
    fn clear(&mut self) {
        self.serial += 1;
        self.context = Context::default();
        self.checks.clear();
        self.files.clear();
        self.loaded = false;
        self.view.take(Page {
            serial: self.serial,
            agent: self.agent.name().into(),
            sessions: self.agent == Agent::Claude,
            ..Page::default()
        });
    }

    /// Shows the agent after this one.
    pub fn next_agent(&mut self, project: &Path) {
        let at = Agent::ALL
            .iter()
            .position(|a| *a == self.agent)
            .unwrap_or(0);
        self.show(Agent::ALL[(at + 1) % Agent::ALL.len()], project);
    }

    pub fn show(&mut self, agent: Agent, project: &Path) {
        if agent != self.agent {
            self.agent = agent;
            self.clear();
        }
        self.refresh(project);
    }

    /// What a window drawn from data is sent: each list and its words cut to what it takes.
    pub fn page_for_window(&self) -> Page {
        let mut page = self.view.page.clone();
        let cut = |words: &mut String| {
            if let Some((at, _)) = words.char_indices().nth(LETTERS) {
                words.truncate(at);
            }
        };
        page.checks.truncate(MOST);
        page.instructions.truncate(MOST);
        page.items.truncate(MOST);
        page.listed.truncate(MOST);
        page.files.truncate(MOST);
        page.checks.iter_mut().for_each(|c| cut(&mut c.message));
        for item in &mut page.items {
            cut(&mut item.name);
            cut(&mut item.about);
        }
        for (name, about) in &mut page.listed {
            cut(name);
            cut(about);
        }
        page
    }

    /// The file a row opens, and the line counting from one; or why it opens none.
    pub fn target(&self, row: Row) -> Result<(PathBuf, Option<usize>), String> {
        let gone = || "Agent Context changed. Choose the row again".to_string();
        match row {
            Row::Check(i) => {
                let check = self.checks.get(i as usize).ok_or_else(gone)?;
                Ok((check.path.clone(), check.line))
            }
            Row::Instruction(i) => {
                let file = (self.context.instructions.get(i as usize)).ok_or_else(gone)?;
                match file.exists() {
                    true => Ok((file.path.clone(), None)),
                    false => Err(format!("{} doesn't exist yet", file.path.display())),
                }
            }
            Row::Item(i) => {
                let item = self.context.items.get(i as usize).ok_or_else(gone)?;
                Ok((item.path.clone(), item.line))
            }
            Row::Listed(i) => {
                let (name, _) = self.view.page.listed.get(i as usize).ok_or_else(gone)?;
                Err(format!(
                    "{name} comes from a plugin, so it has no file here"
                ))
            }
            Row::File(i) => {
                let file = self.files.get(i as usize).ok_or_else(gone)?;
                Ok((file.clone(), None))
            }
            Row::Unknown => Err(gone()),
        }
    }

    pub fn scroll_by(&mut self, delta: isize) {
        self.view.scroll_by(delta, &*self.measure);
    }

    pub fn hit(&self, area: Rect, y: u16) -> Option<Hit> {
        self.view.hit(area, y, &*self.measure)
    }

    /// Acts on a click, and gives the row whose file is left for the app to open.
    pub fn click(&mut self, hit: Hit, project: &Path) -> Option<Row> {
        match self.view.click(hit, &*self.measure)? {
            Hit::Agent => {
                self.next_agent(project);
                None
            }
            Hit::Open(row) => {
                if let Ok((path, _)) = self.target(row) {
                    self.selected = Some(path);
                }
                Some(row)
            }
            Hit::Fold(_) | Hit::More(_) => None,
        }
    }

    pub fn draw(&self, grid: &mut Grid, area: Rect, hover: Option<(u16, u16)>, theme: &Theme) {
        self.view.draw(grid, area, hover, &*self.measure, theme);
    }
}

/// What was read, as it's shown.
fn page_of(read: &Read, serial: u64) -> Page {
    let (project, context) = (read.project.as_path(), &read.context);
    let mut number = 0;
    let instructions = (context.instructions.iter())
        .map(|file| {
            // Only what the agent finds itself is numbered: imports and files read later share
            // their parent's place.
            let found = file.imported_by.is_none() && file.later.is_none() && file.exists();
            number += u32::from(found);
            wire::Instruction {
                name: display_name(&file.path, project),
                number: found.then_some(number),
                depth: file.depth.min(20) as u16,
                imported: file.imported_by.is_some(),
                later: file.later.is_some(),
                scope: file.scope.label().into(),
                lines: file.lines() as u32,
                over: file.limit.is_some_and(|l| file.lines() > l),
                exists: file.exists(),
            }
        })
        .collect();
    let items = (context.items.iter())
        .map(|item| wire::Item {
            kind: match item.kind {
                ItemKind::Skill => wire::Kind::Skill,
                ItemKind::Subagent => wire::Kind::Subagent,
                ItemKind::Command => wire::Kind::Command,
                ItemKind::Hook => wire::Kind::Hook,
                ItemKind::Mcp => wire::Kind::Mcp,
                ItemKind::Extension => wire::Kind::Extension,
            },
            name: item.name.clone(),
            about: item.about.clone(),
            scope: item.scope.label().into(),
        })
        .collect();
    let session = read.session.as_ref();
    let files = (session.into_iter().flat_map(|s| &s.files))
        .map(|file| wire::File {
            name: (file.path.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            folder: match file.path.parent() {
                Some(parent) if parent != project => display_name(parent, project),
                _ => String::new(),
            },
            reads: file.reads as u32,
            edited: file.edits > 0,
            stale: read.stale.contains(&file.path),
            tokens: file.tokens as u64,
        })
        .collect();
    let usage = session.filter(|s| s.breakdown.total > 0).map(|s| {
        let b = s.breakdown;
        let parts = [
            b.system + b.tools,
            b.instructions,
            b.listings + b.mcp,
            b.files,
            b.output + b.messages,
        ];
        wire::Usage {
            window: s.window() as u64,
            total: b.total as u64,
            before: b.before() as u64,
            since: b.conversation() as u64,
            parts: parts.map(|n| n as u64),
        }
    });
    Page {
        serial,
        agent: read.agent.name().into(),
        loaded: true,
        sessions: read.agent == Agent::Claude,
        wrote: session
            .and(read.age)
            .and_then(|when| when.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
        usage,
        checks: (read.checks.iter())
            .map(|check| wire::Check {
                message: check.message.clone(),
                warns: check.kind.warns(),
            })
            .collect(),
        instructions,
        items,
        listed: session
            .map(|s| listed_skills(&s.skills, &context.items))
            .unwrap_or_default(),
        files,
    }
}

/// A path short enough for a row: inside the project, from its top; elsewhere, its name.
fn display_name(path: &Path, project: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = path.parent().unwrap_or(Path::new(""));
    if parent == project {
        return name;
    }
    if let Ok(rel) = path.strip_prefix(project) {
        return rel.display().to_string();
    }
    // Outside the project, the scope beside it says whose it is.
    name
}

/// Skills the session's listing names that no file here defines, as a plugin's.
fn listed_skills(listing: &str, items: &[Item]) -> Vec<(String, String)> {
    let known: HashSet<&str> = items
        .iter()
        .filter(|i| i.kind == ItemKind::Skill)
        .map(|i| i.name.as_str())
        .collect();
    listing
        .lines()
        .filter_map(|l| l.strip_prefix("- "))
        .filter_map(|l| l.split_once(": "))
        .map(|(name, about)| (name.trim(), about.trim()))
        .filter(|(name, _)| {
            let bare = name.rsplit(':').next().unwrap_or(name);
            !known.contains(name) && !known.contains(bare)
        })
        .map(|(name, about)| (name.to_string(), about.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_agent::context::Scope;

    #[test]
    fn plugin_skills_are_those_with_no_file_here() {
        let items = vec![Item {
            kind: ItemKind::Skill,
            name: "terminal-browser".into(),
            about: String::new(),
            scope: Scope::User,
            path: PathBuf::from("/x/SKILL.md"),
            line: None,
        }];
        let listing = "- terminal-browser: A browser\n- cellix:cellix-review: Read comments\n";
        assert_eq!(
            listed_skills(listing, &items),
            [(
                "cellix:cellix-review".to_string(),
                "Read comments".to_string()
            )]
        );
    }
}
