//! Compass for a state window (1.32): what it's sent of this workspace's Compass, and what
//! its presses do here. A press does what the same press does in this window, through the
//! same handler, but for what reads this window's own view of Compass: whether its sidebar
//! has research picked comes with the press, and a preview opens in the window that asked.

use cellix_review::compass::{self as model, Kind as ProjectKind, Press};

use std::collections::BTreeMap;

use cellix_review::compass::brief::Recommendation;
use cellix_review::compass::{BriefAct, BriefPress};

use super::App;
use crate::compass_view::{BriefAction, Hit};

impl App {
    pub(crate) fn state_catch_up(&mut self) {
        self.catch_up_workspace();
    }

    /// What a state window is sent of Compass: what it read and is doing, with the tracked
    /// project of this workspace's folder.
    pub(crate) fn state_compass(&self) -> model::Shown {
        let mut shown = self.compass.shown(&[self.workspace.root()]);
        shown.give = Some(self.state_givers());
        shown
    }

    /// Gives a recommendation of the project at `root` to one its ▾'s menu offered a state
    /// window (1.40), as this window's own menu gives it: made a to-do here, so only from the
    /// workspace's own project, and not from a preview.
    fn state_brief_give(
        &mut self,
        root: std::path::PathBuf,
        preview: bool,
        id: &str,
        to: cellix_wire::compass::GiveTo,
    ) -> Result<(), String> {
        let to = Self::state_give_target(to)?;
        if preview {
            return Err("Track this workspace to give its recommendations".into());
        }
        let brief = (self.compass.briefs.get(&root))
            .ok_or_else(|| "That isn't a project Compass tracks here".to_string())?;
        if !brief.recommendations.iter().any(|rec| rec.id == id) {
            return Err("That recommendation isn't in the Brief now".into());
        }
        let here = self.workspace.root() == root
            || dunce::canonicalize(self.workspace.root()).is_ok_and(|workspace| {
                dunce::canonicalize(&root).is_ok_and(|project| workspace == project)
            });
        if !here {
            return Err(format!(
                "Open {} as a workspace to use its To-dos and comments.",
                root.display()
            ));
        }
        // What stops it is the window's to hear; what it came to is said here too.
        if let Some(said) = self.give_now(crate::give::Giving::Brief(root, id.to_string()), to)? {
            self.say_given(said, false);
        }
        Ok(())
    }

    /// Opens `file` of the tracked project at `root` for a state window's Compass (1.38), as
    /// this window's own Compass opens it: a Brief's evidence, which may end in `:line`, where
    /// `evidence`, otherwise a path from the project's folder. Refused for a root that isn't a
    /// tracked project's, and for a file outside its folder, by `..`, a root of its own or a
    /// link out. Says which document it is, and the evidence's line.
    pub(crate) fn state_compass_open(
        &mut self,
        root: &std::path::Path,
        file: &str,
        evidence: bool,
    ) -> Result<(cellix_wire::state::ObjectId, Option<u32>), String> {
        if !(self.compass.tracking.tracked.iter()).any(|t| t.folder == root) {
            return Err("That isn't a project Compass tracks here".into());
        }
        let (path, line) = if evidence {
            super::brief::evidence_file(root, file).map_err(|e| e.to_string())?
        } else {
            let path = super::brief::inside(root, std::path::Path::new(file))
                .map_err(|e| format!("Couldn't open {file}: {e}"))?;
            (path, None)
        };
        self.open_compass_path(path, line, file)
    }

    fn open_compass_path(
        &mut self,
        path: std::path::PathBuf,
        line: Option<usize>,
        file: &str,
    ) -> Result<(cellix_wire::state::ObjectId, Option<u32>), String> {
        self.open(&path)
            .map_err(|e| format!("Couldn't open {file}: {e}"))?;
        let object = (self.editors.iter())
            .find(|e| e.buffer.path() == Some(path.as_path()))
            .map(|e| e.object)
            .ok_or_else(|| format!("{file} isn't a text file"))?;
        Ok((object, line.and_then(|n| u32::try_from(n).ok())))
    }

    pub(crate) fn state_brief_evidence(
        &mut self,
        root: &std::path::Path,
        preview: bool,
        link: &str,
    ) -> Result<(cellix_wire::state::ObjectId, Option<u32>), String> {
        let missing = "That evidence is no longer listed";
        let (project, brief) = if preview {
            let report = self
                .compass
                .preview_for(root)
                .and_then(|p| p.report.as_ref())
                .ok_or(missing)?;
            (&report.project, &report.brief)
        } else {
            (
                self.compass.project(root).ok_or(missing)?,
                self.compass.briefs.get(root).ok_or(missing)?,
            )
        };
        if !super::brief::listed_evidence(project, brief, link) {
            return Err(missing.into());
        }
        let (path, line) = super::brief::evidence_file(root, link).map_err(|e| e.to_string())?;
        self.open_compass_path(path, line, link)
    }

    /// The pictures of the research paper of the tracked project at `root`, as paths the
    /// page draws them by, for a state window's `Press::Pictures` (1.43): none where the
    /// paper names none that were found.
    pub(crate) fn state_compass_figures(
        &self,
        root: &std::path::Path,
    ) -> Result<Vec<std::path::PathBuf>, String> {
        if !(self.compass.tracking.tracked.iter()).any(|t| t.folder == root) {
            return Err("That isn't a project Compass tracks here".into());
        }
        Ok((self.compass.project(root))
            .and_then(|p| p.research.as_ref())
            .map(|research| {
                (research.figures.iter())
                    .filter_map(|f| f.path.as_ref().map(|p| root.join(p)))
                    .collect()
            })
            .unwrap_or_default())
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
            Press::Discuss { .. } => return Err("Open the Brief in this window".into()),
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
            Press::AskAll { .. } | Press::AnswerAll { .. } => {
                return Err("There is no question here".into());
            }
            Press::CatchUpTab if self.catch_up_tab_id().is_none() => {
                return Err("The catch-up tab hasn't joined yet. Try again shortly".into());
            }
            Press::CatchUpTab => Hit::CatchUpTab,
            Press::CatchUpStop => Hit::CatchUpStop,
            Press::CatchUpSend => Hit::CatchUpSend,
            Press::Scout(root) => Hit::Scout(root),
            Press::ProjectTodo(root, words) => {
                self.compass_todo(root, &words);
                return Ok(());
            }
            Press::ProjectRun(root, id) => {
                self.plan_suggested_run(root, &id);
                return Ok(());
            }
            Press::Todo(words) => Hit::Todo(words),
            Press::PlanRun(id) => Hit::PlanRun(id),
            Press::ManageHarness(root) => Hit::ManageHarness(root),
            Press::SummarySettings => Hit::BriefSummarySettings,
            Press::AdoptHarness(root) => Hit::AdoptHarness(root),
            Press::Ask(question) => {
                let question = question.trim();
                if question.is_empty() {
                    return Err("Write a question first".into());
                }
                self.ask_compass(question);
                return Ok(());
            }
            Press::Brief {
                root,
                preview,
                press: BriefPress::GiveTo(id, to),
            } => return self.state_brief_give(root, preview, &id, to),
            Press::Brief {
                root,
                preview,
                press,
            } => {
                let (hit, selected) = brief_hit(press)?;
                self.brief_do(root, (preview, &selected), hit, None);
                return Ok(());
            }
            // Answered with the document it opened, which the server tells that window alone.
            Press::Open { .. } => return Err("Not something this server does".into()),
            // Decoded for the window that asked, by its link (`state_compass_figures`).
            Press::Chart(_) | Press::Pictures(_) => {
                return Err("Not something this server does".into());
            }
            Press::Unknown(_) => return Err("Not something this server does".into()),
        };
        self.use_compass_hit(hit);
        Ok(())
    }
}

/// The window's press in a Brief as this window's own, with what it had selected.
fn brief_hit(press: BriefPress) -> Result<(Hit, BTreeMap<String, Recommendation>), String> {
    let one = |act| match act {
        BriefAct::Request => BriefAction::Request,
        BriefAct::Defer => BriefAction::Defer,
        BriefAct::Ignore => BriefAction::Ignore,
        BriefAct::Restore => BriefAction::Restore,
        BriefAct::Schedule => BriefAction::Schedule,
    };
    let mut selected = BTreeMap::new();
    let hit = match press {
        BriefPress::Refresh => Hit::BriefRefresh,
        BriefPress::Write => Hit::BriefWrite,
        BriefPress::Evidence(link) => Hit::BriefEvidence(link),
        BriefPress::Give(id) => Hit::BriefGive(id),
        // Done before a press becomes a hit (`state_brief_give`).
        BriefPress::GiveTo(..) => return Err("Not something this server does".into()),
        BriefPress::Act(id, act) => Hit::BriefAction(id, one(act)),
        BriefPress::Selected(act, recs) => {
            selected = (recs.into_iter())
                .map(|rec| (rec.id.clone(), rec))
                .collect();
            match act {
                BriefAct::Request => Hit::BriefRequestSelected,
                BriefAct::Ignore => Hit::BriefIgnoreSelected,
                BriefAct::Schedule => Hit::BriefScheduleSelected,
                BriefAct::Defer | BriefAct::Restore => {
                    return Err("Not something done to a selection".into());
                }
            }
        }
        BriefPress::Unknown(_) => return Err("Not something this server does".into()),
    };
    Ok((hit, selected))
}
