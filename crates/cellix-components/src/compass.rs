//! Compass as a window draws it (#115 step 5). The view reads what Compass read through
//! [`Source`]: a window that reads projects itself answers from its own reader, and a state
//! window from a [`Replica`] of what its server read, so both draw the same cells.

pub mod press;
mod runs;
#[cfg(test)]
pub(crate) mod tests;
pub mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cellix_render::Bitmap;
use cellix_wire::compass::brief::Brief;
use cellix_wire::compass::{Drift, LocalBrief, Project, Running, Shown, Since, Tracked};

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
    /// When the person last looked at a tracked project, where they have.
    fn seen(&self, folder: &Path) -> Option<u64>;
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

/// What a server read for Compass, held where it's drawn: what it sent, and figures' pixels
/// with their size in cells, by path, as they come.
#[derive(Clone, Debug, Default)]
pub struct Replica {
    /// Batch in which these rows came.
    pub revision: u64,
    pub shown: Shown,
    pub pictures: HashMap<PathBuf, (Bitmap, f32, f32)>,
}

impl Replica {
    pub fn new(shown: Shown) -> Self {
        let mut replica = Self::default();
        replica.take(shown);
        replica
    }

    /// Takes what the server sent: its figures (1.43) are held by the bitmaps they name,
    /// whose pixels the client puts in as it holds them, as a program's pictures are.
    pub fn take(&mut self, shown: Shown) {
        self.pictures = (shown.pictures.iter())
            .map(|p| {
                let bitmap = Bitmap {
                    id: p.bitmap,
                    width: 0,
                    height: 0,
                    kind: cellix_render::Pixels::Rgba,
                    pixels: std::sync::Arc::new(Vec::new()),
                };
                (p.path.clone(), (bitmap, p.width, p.height))
            })
            .collect();
        self.shown = shown;
    }
}

impl Source for Replica {
    fn projects(&self) -> &[Project] {
        &self.shown.projects
    }

    fn tracked_folders(&self) -> &[Tracked] {
        &self.shown.tracked
    }

    fn tracked(&self, folder: &Path) -> Option<&Tracked> {
        let shown = &self.shown;
        shown
            .tracked
            .iter()
            .find(|t| t.folder == folder)
            .or_else(|| {
                shown
                    .folders
                    .iter()
                    .find(|(f, _)| f == folder)
                    .and_then(|(_, t)| t.as_ref())
            })
    }

    fn fresh(&self) -> bool {
        self.shown.fresh
    }

    fn seen(&self, folder: &Path) -> Option<u64> {
        (self.shown.seen.iter())
            .find(|(f, _)| f == folder)
            .map(|(_, at)| *at)
    }

    fn last_read(&self) -> Option<u64> {
        self.shown.last_read
    }

    fn brief_busy(&self) -> Option<&Path> {
        self.shown.brief_busy.as_deref()
    }

    fn brief(&self, root: &Path) -> Option<&Brief> {
        self.shown
            .briefs
            .iter()
            .find(|(r, _)| r == root)
            .map(|(_, b)| b)
    }

    fn current_synthesis(&self, root: &Path) -> bool {
        self.shown.current_syntheses.iter().any(|r| r == root)
    }

    fn summary_agent(&self) -> Option<&str> {
        self.shown.summary_agent.as_deref()
    }

    fn writing_summary(&self) -> Option<&Path> {
        self.shown.writing_summary.as_deref()
    }

    fn answering(&self) -> Option<&str> {
        self.shown.answering.as_deref()
    }

    fn summaries_a_day(&self) -> usize {
        self.shown.summaries_a_day
    }

    fn drift(&self, root: &Path, since: Since) -> Option<Option<&Drift>> {
        self.shown
            .drifts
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
        self.shown.running.as_ref()
    }

    fn preview(&self, root: &Path) -> Option<Previewed<'_>> {
        self.shown
            .preview
            .as_ref()
            .filter(|p| p.folder == root)
            .map(|p| Previewed {
                report: p.report.as_ref(),
                error: p.error.as_deref(),
                loading: p.loading,
            })
    }
}
