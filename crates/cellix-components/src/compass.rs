//! Compass as a window draws it (#115 step 5). The view reads what Compass read through
//! [`Source`]: a window that reads projects itself answers from its own reader, and a state
//! window from a [`Replica`] of what its server read, so both draw the same cells.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cellix_render::Bitmap;
use cellix_wire::compass::brief::Brief;
use cellix_wire::compass::{Drift, LocalBrief, Project, Running, Since, Tracked};

/// Milliseconds since the epoch, the clock every Compass date is measured against.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0))
}

/// A paper's figure as it's drawn: its pixels and its size in cells.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    pub bitmap: &'a Bitmap,
    pub width: f32,
    pub height: f32,
}

/// A workspace's read-only preview, as the page shows it.
#[derive(Clone, Copy, Debug)]
pub struct Previewed<'a> {
    pub report: Option<&'a LocalBrief>,
    pub error: Option<&'a str>,
    /// Whether it's being read now.
    pub loading: bool,
}

/// What Compass has read and is doing, as its views ask for it.
pub trait Source {
    /// The tracked projects as read, in the order they're tracked; empty before the first read.
    fn projects(&self) -> &[Project];
    /// What's tracked, whether read yet or not.
    fn tracked_folders(&self) -> &[Tracked];
    /// The tracked project a workspace's folder belongs to.
    fn tracked(&self, folder: &Path) -> Option<&Tracked>;
    /// Whether the projects are a read of what's tracked now.
    fn fresh(&self) -> bool;
    /// When the latest read reached the window.
    fn last_read(&self) -> Option<u64>;
    /// The project whose brief is being made now.
    fn brief_busy(&self) -> Option<&Path>;
    fn brief(&self, root: &Path) -> Option<&Brief>;
    /// Whether a project's brief has a summary of its current evidence.
    fn current_synthesis(&self, root: &Path) -> bool;
    /// The agent that would write a brief's summary, where one is installed.
    fn summary_agent(&self) -> Option<&str>;
    /// The project whose summary an agent is writing now.
    fn writing_summary(&self) -> Option<&Path>;
    /// The question an agent is answering for Ask Compass now, by its id.
    fn answering(&self) -> Option<&str>;
    /// How many summaries a day the Default agent may write by itself.
    fn summaries_a_day(&self) -> usize;
    /// What drifted in a project since a moment: None until it's been read, then what it found.
    fn drift(&self, root: &Path, since: Since) -> Option<Option<&Drift>>;
    /// A paper's figure, by its path, where it's been read.
    fn picture(&self, path: &Path) -> Option<Picture<'_>>;
    /// The catch-up running in this window, if one is.
    fn running(&self) -> Option<&Running>;
    /// The read-only preview of the workspace at `root`, if one was asked for.
    fn preview(&self, root: &Path) -> Option<Previewed<'_>>;

    fn project(&self, root: &Path) -> Option<&Project> {
        self.projects().iter().find(|p| p.root == root)
    }

    /// How many things need the person across every tracked project.
    fn needs_count(&self) -> usize {
        self.projects().iter().map(|p| p.needs_shown().len()).sum()
    }
}

/// A preview as it was sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub folder: PathBuf,
    pub report: Option<LocalBrief>,
    pub error: Option<String>,
    pub loading: bool,
}

/// What a server read for Compass, held where it's drawn. Pictures are figures' pixels and
/// their size in cells, by path.
#[derive(Clone, Debug, Default)]
pub struct Replica {
    pub projects: Vec<Project>,
    pub tracked: Vec<Tracked>,
    /// The tracked project each workspace folder belongs to, found where the folders are.
    pub folders: Vec<(PathBuf, Option<Tracked>)>,
    pub fresh: bool,
    pub last_read: Option<u64>,
    pub brief_busy: Option<PathBuf>,
    pub briefs: HashMap<PathBuf, Brief>,
    pub current_syntheses: HashSet<PathBuf>,
    pub summary_agent: Option<String>,
    pub writing_summary: Option<PathBuf>,
    pub answering: Option<String>,
    pub summaries_a_day: usize,
    pub drifts: Vec<((PathBuf, Since), Option<Drift>)>,
    pub pictures: HashMap<PathBuf, (Bitmap, f32, f32)>,
    pub running: Option<Running>,
    pub preview: Option<Preview>,
}

impl Source for Replica {
    fn projects(&self) -> &[Project] {
        &self.projects
    }

    fn tracked_folders(&self) -> &[Tracked] {
        &self.tracked
    }

    fn tracked(&self, folder: &Path) -> Option<&Tracked> {
        self.tracked
            .iter()
            .find(|t| t.folder == folder)
            .or_else(|| {
                self.folders
                    .iter()
                    .find(|(f, _)| f == folder)
                    .and_then(|(_, t)| t.as_ref())
            })
    }

    fn fresh(&self) -> bool {
        self.fresh
    }

    fn last_read(&self) -> Option<u64> {
        self.last_read
    }

    fn brief_busy(&self) -> Option<&Path> {
        self.brief_busy.as_deref()
    }

    fn brief(&self, root: &Path) -> Option<&Brief> {
        self.briefs.get(root)
    }

    fn current_synthesis(&self, root: &Path) -> bool {
        self.current_syntheses.contains(root)
    }

    fn summary_agent(&self) -> Option<&str> {
        self.summary_agent.as_deref()
    }

    fn writing_summary(&self) -> Option<&Path> {
        self.writing_summary.as_deref()
    }

    fn answering(&self) -> Option<&str> {
        self.answering.as_deref()
    }

    fn summaries_a_day(&self) -> usize {
        self.summaries_a_day
    }

    fn drift(&self, root: &Path, since: Since) -> Option<Option<&Drift>> {
        self.drifts
            .iter()
            .find(|((r, s), _)| r == root && *s == since)
            .map(|(_, found)| found.as_ref())
    }

    fn picture(&self, path: &Path) -> Option<Picture<'_>> {
        self.pictures
            .get(path)
            .map(|(bitmap, width, height)| Picture {
                bitmap,
                width: *width,
                height: *height,
            })
    }

    fn running(&self) -> Option<&Running> {
        self.running.as_ref()
    }

    fn preview(&self, root: &Path) -> Option<Previewed<'_>> {
        self.preview
            .as_ref()
            .filter(|p| p.folder == root)
            .map(|p| Previewed {
                report: p.report.as_ref(),
                error: p.error.as_deref(),
                loading: p.loading,
            })
    }
}
