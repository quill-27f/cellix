//! The open file's history under the Explorer, as VS Code's Timeline: the commits that
//! changed it, newest first, each opening its diff against the commit before.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use cellix_components::timeline as shared;
pub use cellix_components::timeline::{Commit, Hit, SHOWN, Told};
use cellix_render::{Grid, Measure, Rect};

use crate::theme::Theme;

/// Commits read for a file, for the palette's longer list.
pub const READ: usize = 200;
#[derive(Debug, Default)]
pub struct Timeline {
    /// The file it's for, relative to the workspace.
    pub path: Option<PathBuf>,
    pub commits: Vec<cellix_review::Commit>,
    /// The agent that made each commit an agent made, by its hash, from the audit trail.
    pub agents: std::collections::HashMap<String, String>,
    pub folded: bool,
    reading: Option<(PathBuf, Receiver<Read>)>,
}

/// A file's history as it's read: its commits, and the agents that made them.
type Read = (
    Vec<cellix_review::Commit>,
    std::collections::HashMap<String, String>,
);

impl Timeline {
    /// Follows the file in view, reading its history away from the screen when it changes.
    pub fn follow(&mut self, root: &Path, path: Option<PathBuf>) {
        let reading = self.reading.as_ref().map(|(p, _)| p);
        if path == self.path || (path.is_some() && path.as_ref() == reading) {
            return;
        }
        self.reading = None;
        self.commits.clear();
        self.path = path.clone();
        let Some(path) = path else {
            return;
        };
        let (done, receiver) = crate::wake::channel();
        let (root, file) = (root.to_path_buf(), path.clone());
        std::thread::spawn(move || {
            let commits = cellix_review::file_history(&root, &file, READ);
            // Which of them an agent made, from the audit trail (to-do 29).
            let trail = cellix_review::tasks::trail(&root);
            let agents = (commits.iter())
                .filter_map(|c| Some((c.hash.clone(), trail.commit(&c.hash)?.agent.clone())))
                .collect();
            let _ = done.send((commits, agents));
        });
        self.reading = Some((path, receiver));
    }

    /// Reads it again, as after a commit.
    pub fn reread(&mut self, root: &Path) {
        let path = self.path.take();
        self.reading = None;
        self.follow(root, path);
    }

    /// Takes in a finished read. Returns true if it arrived.
    pub fn poll(&mut self) -> bool {
        let Some((commits, agents)) = self.reading.as_ref().and_then(|(_, r)| r.try_recv().ok())
        else {
            return false;
        };
        self.reading = None;
        self.commits = commits;
        self.agents = agents;
        true
    }

    /// What's drawn of it: the newest, and how many there are.
    pub fn told(&self) -> Told {
        let name = self.path.as_ref().and_then(|p| p.file_name());
        let commits = self.commits.iter().take(SHOWN).map(|commit| Commit {
            hash: commit.hash.clone(),
            summary: commit.summary.clone(),
            time: commit.time,
            agent: self.agents.get(&commit.hash).cloned(),
        });
        Told {
            id: 0,
            name: name.map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            reading: self.reading.is_some(),
            total: self.commits.len() as u32,
            commits: commits.collect(),
        }
    }

    /// The tree's part of the sidebar, and the timeline's under it.
    pub fn split(&self, area: Rect) -> (Rect, Option<Rect>) {
        shared::split(&self.told(), self.folded, area)
    }

    pub fn hit(&self, area: Rect, x: u16, y: u16) -> Option<Hit> {
        shared::hit(&self.told(), self.folded, area, (x, y))
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        look: (i64, &dyn Measure),
        theme: &Theme,
    ) {
        shared::draw((&self.told(), self.folded), grid, area, hover, look, theme);
    }
}
