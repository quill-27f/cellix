//! A press names an item in the reading this connection painted. Compare
//! that item with the next reading (if any) and with the live Compass.
//! Neither a different project nor a reorder can change the target.

use std::path::Path;

use cellix_components::compass::{Replica, Source, view};
use cellix_wire::compass::{
    BriefPress, Press, Research, RunWatch, Tracked, scoreboard::Suggestion,
};

pub(super) struct Reading {
    pub rows: Replica,
    pub tab: Option<usize>,
}

fn tracked<'a>(source: &'a dyn Source, root: &Path) -> Option<&'a Tracked> {
    source.tracked_folders().iter().find(|t| t.folder == root)
}

fn research<'a>(source: &'a dyn Source, root: &Path) -> Option<&'a Research> {
    source.project(root)?.research.as_ref()
}

fn suggestion<'a>(source: &'a dyn Source, root: &Path, id: &str) -> Option<&'a Suggestion> {
    research(source, root)?
        .scout
        .as_ref()?
        .suggestions
        .iter()
        .find(|s| s.id == id)
}

fn recommendation<'a>(
    source: &'a dyn Source,
    root: &Path,
    id: &str,
) -> Option<&'a cellix_wire::compass::brief::Recommendation> {
    source
        .brief(root)?
        .recommendations
        .iter()
        .find(|r| r.id == id)
}

fn follow_up(source: &dyn Source, root: &Path, words: &str) -> bool {
    research(source, root).is_some_and(|r| {
        r.manuscript
            .iter()
            .filter_map(|s| s.follow_up())
            .chain(r.runs.iter().filter_map(|r| r.follow_up()))
            .any(|w| w == words)
    })
}

pub(super) fn lists(research: &Research, watch: &RunWatch) -> bool {
    [&watch.run, &watch.pinned]
        .into_iter()
        .flatten()
        .all(|folder| research.runs.iter().any(|r| &r.folder == folder))
}

impl Reading {
    pub fn same_notes(&self, now: &dyn Source, root: &Path) -> bool {
        let (Some(a), Some(b)) = (self.rows.project(root), now.project(root)) else {
            return false;
        };
        let notes = view::review_notes(a);
        !notes.is_empty()
            && notes
                .into_iter()
                .map(|i| &a.events[i])
                .eq(view::review_notes(b).into_iter().map(|i| &b.events[i]))
    }

    pub fn matches(&self, now: &dyn Source, tab: Option<usize>, press: &Press) -> bool {
        let sent = &self.rows;
        let same_project =
            |root: &Path| tracked(sent, root).is_some_and(|t| tracked(now, root) == Some(t));
        let same_folder = |root: &Path| {
            sent.shown
                .folders
                .iter()
                .any(|(f, t)| f == root && t.as_ref() == now.tracked(root))
        };
        let same_rec = |root: &Path, id: &str| {
            let Some(before) = recommendation(sent, root, id) else {
                return false;
            };
            let old = sent.project(root).and_then(|p| p.brief_states.get(id));
            let new = now.project(root).and_then(|p| p.brief_states.get(id));
            recommendation(now, root, id) == Some(before) && old == new
        };
        match press {
            // The opener still checks tracking and resolves the relative
            // path inside the named root, including on an invalid request.
            Press::Open { root, .. } => tracked(sent, root) == tracked(now, root),
            Press::Track { .. } | Press::Preview { .. } | Press::Ask(_) => sent
                .shown
                .folders
                .first()
                .is_some_and(|(root, _)| same_folder(root)),
            Press::TrackFolder(root) => same_folder(root),
            // The command names the workspace, which can be a subfolder
            // of the project. Its full tracking entry must still match.
            Press::Untrack(root) => same_project(root) || same_folder(root),
            Press::SwitchKind(root) | Press::Scout(root) => same_project(root),
            Press::ManageHarness(root) => same_project(root) || same_folder(root),
            Press::AdoptHarness(root) => {
                (same_project(root) || same_folder(root))
                    && sent.project(root).and_then(|p| p.harness.as_ref())
                        == now.project(root).and_then(|p| p.harness.as_ref())
            }
            Press::CatchUp(root) | Press::CatchUpLater(root) => {
                same_project(root)
                    && sent.project(root).map(|p| &p.catch_ups)
                        == now.project(root).map(|p| &p.catch_ups)
                    && sent.running() == now.running()
            }
            Press::CatchUpStop | Press::CatchUpTab | Press::CatchUpSend => {
                let (Some(a), Some(b)) = (sent.running(), now.running()) else {
                    return false;
                };
                a.root == b.root
                    && a.id == b.id
                    && a.agent == b.agent
                    && self.tab == tab
                    && (!matches!(press, Press::CatchUpSend) || a == b)
            }
            Press::Answer { root, id, .. } => {
                same_project(root)
                    && sent.project(root).is_some_and(|p| {
                        p.events.iter().find(|e| e.id == *id).is_some_and(|e| {
                            now.project(root).is_some_and(|p| p.events.contains(e))
                        })
                    })
            }
            Press::AskAll { root, .. } => same_project(root) && self.same_notes(now, root),
            Press::ProjectTodo(root, words) => {
                same_project(root) && follow_up(sent, root, words) && follow_up(now, root, words)
            }
            Press::ProjectRun(root, id) => {
                same_project(root)
                    && suggestion(sent, root, id)
                        .is_some_and(|s| suggestion(now, root, id) == Some(s))
            }
            Press::Chart(Some(w)) => {
                // Metrics advance while the chart is up. A run is watched by
                // folder. The chart handler refuses an unlisted folder.
                let offered = research(sent, &w.root).is_some_and(|r| lists(r, w));
                same_project(&w.root)
                    && offered == research(now, &w.root).is_some_and(|r| lists(r, w))
            }
            Press::Discuss { root, id, .. } => same_project(root) && same_rec(root, id),
            Press::Brief {
                press: BriefPress::Give(_),
                ..
            }
            | Press::Todo(_)
            | Press::PlanRun(_) => false,
            Press::Brief {
                root,
                preview,
                press,
            } => {
                if let BriefPress::GiveTo(id, _) = press {
                    // Give itself explains invalid projects, previews, missing
                    // recommendations and closed tabs. Never let a newly
                    // appeared recommendation stand in for a missing one.
                    return *preview
                        || (recommendation(sent, root, id).is_none()
                            && recommendation(now, root, id).is_none())
                        || (same_project(root) && same_rec(root, id));
                }
                if *preview {
                    return sent.preview(root).is_some() && now.preview(root).is_some();
                }
                same_project(root)
                    && match press {
                        BriefPress::Act(id, _) => same_rec(root, id),
                        BriefPress::Selected(_, recs) => recs.iter().all(|r| same_rec(root, &r.id)),
                        BriefPress::Write => {
                            sent.brief(root) == now.brief(root)
                                && sent.summary_agent() == now.summary_agent()
                        }
                        BriefPress::Evidence(_) | BriefPress::Refresh => true,
                        _ => false,
                    }
            }
            // AnswerAll is checked against this connection's private question
            // and the on-disk notes when it is answered.
            Press::AnswerAll { .. }
            | Press::Chart(None)
            | Press::SummarySettings
            | Press::Refresh
            | Press::Looked(_)
            | Press::Pictures(_)
            | Press::Drift(..) => true,
            Press::Unknown(_) => false,
        }
    }
}
