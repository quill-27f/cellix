//! Selection and navigation use the same series as the chart, in either window.

use super::view::{RunsPick, nearest};
use cellix_input::{Command, Direction};
use cellix_wire::compass::Research;

impl RunsPick {
    /// Keep a selected folder through a reorder. With no valid selection,
    /// choose the first run, or the first reference in a published-only table.
    pub fn follow(&mut self, research: &Research) {
        let has_run = self
            .run
            .as_ref()
            .is_some_and(|folder| research.runs.iter().any(|r| r.folder == *folder));
        if !has_run
            && self
                .reference
                .as_ref()
                .is_none_or(|p| !research.reference.contains(p))
        {
            self.run = research.runs.first().map(|r| r.folder.clone());
            self.reference = if self.run.is_none() {
                research.reference.first().cloned()
            } else {
                None
            };
            self.top = None;
            self.step = None;
        }
        if self
            .pinned
            .as_ref()
            .is_some_and(|folder| !research.runs.iter().any(|r| r.folder == *folder))
            || self.pinned == self.run
        {
            self.pinned = None;
        }
        self.history.retain(|name, _| {
            self.run.as_ref() == Some(name) || self.pinned.as_ref() == Some(name)
        });
    }

    pub fn choose_metric(&mut self) {
        let Some((_, history)) = self
            .run
            .as_ref()
            .and_then(|folder| self.history.get(folder))
        else {
            return;
        };
        if history.metric(&self.metric).is_none()
            && let Some(first) = history.series.first()
        {
            self.metric = first.metric.clone();
        }
    }

    fn folder(research: &Research, row: usize) -> Option<String> {
        research
            .runs
            .get(row.checked_sub(research.reference.len())?)
            .map(|r| r.folder.clone())
    }

    pub fn pin(&mut self, research: &Research, row: usize) {
        let Some(folder) = Self::folder(research, row) else {
            return;
        };
        self.pinned = (self.pinned.as_ref() != Some(&folder) && self.run.as_ref() != Some(&folder))
            .then_some(folder);
        self.step = None;
    }

    pub fn pick(&mut self, research: &Research, row: usize, first: Option<usize>) {
        let folder = Self::folder(research, row);
        let reference = research.reference.get(row);
        if folder.is_none() && reference.is_none() {
            return;
        }
        if self.pinned.is_some() && self.pinned == folder {
            self.pinned = self.run.take();
        }
        self.run = folder;
        self.reference = reference.cloned();
        self.top = first;
        self.step = None;
        self.follow(research);
    }

    pub fn navigate(&mut self, research: &Research, command: Command) {
        if let Command::Move(direction, _) = command {
            let Some((_, history)) = self
                .run
                .as_ref()
                .and_then(|folder| self.history.get(folder))
            else {
                return;
            };
            let Some(series) = history
                .metric(&self.metric)
                .filter(|s| !s.points.is_empty())
            else {
                return;
            };
            let last = series.points.len() - 1;
            let at = self
                .step
                .and_then(|step| nearest(series, step))
                .unwrap_or(last);
            let at = match direction {
                Direction::Left => at.saturating_sub(1),
                Direction::Right => (at + 1).min(last),
                Direction::Top => 0,
                Direction::Bottom => last,
                _ => return,
            };
            self.step = Some(series.points[at].0);
            return;
        }
        let (base, count, current) = if research.runs.is_empty() {
            let current = self
                .reference
                .as_ref()
                .and_then(|row| research.reference.iter().position(|p| p == row));
            (0, research.reference.len(), current)
        } else {
            let current = self
                .run
                .as_ref()
                .and_then(|folder| research.runs.iter().position(|r| r.folder == *folder));
            (research.reference.len(), research.runs.len(), current)
        };
        if count > 0 {
            let index = if command == Command::Indent {
                current.map_or(0, |i| (i + 1).min(count - 1))
            } else {
                current.map_or(0, |i| i.saturating_sub(1))
            };
            self.pick(research, base + index, None);
        }
    }
}
