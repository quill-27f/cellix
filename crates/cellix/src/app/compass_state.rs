//! Compass for a state window (1.32): what it's sent of this workspace's Compass, and what
//! its presses do here. A press does what the same press does in this window, through the
//! same handler, but for what reads this window's own view of Compass: whether its sidebar
//! has research picked comes with the press, and a preview opens in the window that asked.

use cellix_review::compass::{self as model, Kind as ProjectKind, Press};

use super::App;
use crate::compass_view::Hit;

impl App {
    /// What a state window is sent of Compass: what it read and is doing, with the tracked
    /// project of this workspace's folder.
    pub(crate) fn state_compass(&self) -> model::Shown {
        self.compass.shown(&[self.workspace.root()])
    }

    /// Does what a state window's Compass press asks.
    pub(crate) fn state_compass_press(&mut self, press: Press) -> Result<(), String> {
        let kind = |research| {
            if research {
                ProjectKind::Research
            } else {
                ProjectKind::Product
            }
        };
        let hit = match press {
            Press::Track { research } => {
                self.track_workspace(kind(research));
                return Ok(());
            }
            Press::Preview { research } => {
                let root = self.workspace.root().to_path_buf();
                return (self.compass)
                    .preview_brief(model::Tracked::new(root, kind(research)))
                    .map_err(|error| format!("Couldn't read this workspace: {error}"));
            }
            Press::Looked(roots) => {
                return (self.compass)
                    .look(&roots)
                    .map_err(|e| format!("Compass couldn't keep when you looked: {e}"));
            }
            Press::Drift(root, since) => {
                self.compass.drift(&root, since);
                return Ok(());
            }
            Press::Refresh => {
                self.compass.read();
                return Ok(());
            }
            Press::TrackFolder(folder) => Hit::TrackFolder(folder),
            Press::Untrack(root) => Hit::Untrack(root),
            Press::SwitchKind(root) => Hit::SwitchKind(root),
            Press::Answer {
                root,
                id,
                yes: true,
            } => Hit::Confirm(root, id),
            Press::Answer {
                root,
                id,
                yes: false,
            } => Hit::Dismiss(root, id),
            Press::CatchUp(root) => Hit::CatchUp(root),
            Press::CatchUpLater(root) => Hit::CatchUpLater(root),
            Press::CatchUpStop => Hit::CatchUpStop,
            Press::CatchUpSend => Hit::CatchUpSend,
            Press::Scout(root) => Hit::Scout(root),
            Press::Todo(words) => Hit::Todo(words),
            Press::PlanRun(id) => Hit::PlanRun(id),
            Press::AdoptHarness(root) => Hit::AdoptHarness(root),
            Press::Unknown(_) => return Err("Not something this server does".into()),
        };
        self.use_compass_hit(hit);
        Ok(())
    }
}
