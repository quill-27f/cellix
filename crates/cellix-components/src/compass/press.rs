//! What a press on Compass does in a window that draws it from what a server sent (#115 step
//! 5): it changes the window's own page or sidebar, as the frame route's window changes its
//! own, or it's sent to the server as `Press`es, which run through the same handler as the
//! server's own window's presses. What the state route doesn't do yet is said, never dropped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cellix_wire::compass::{BriefAct, BriefPress, Press};

use super::Source;
use super::view::{self, BriefAction, Hit, Page, Side, View};

/// What came of a press.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Then {
    /// For the server, in order.
    pub send: Vec<Press>,
    /// For the person: what this route doesn't do yet, or why nothing happened.
    pub say: Option<String>,
    /// The page's opened part should be scrolled into view, as the frame route reveals it.
    pub reveal: bool,
    /// Give's ▾ was pressed: the menu of everyone else, for this recommendation of the project
    /// at this folder, from its preview or not (1.40).
    pub give_menu: Option<(PathBuf, bool, String)>,
}

impl Then {
    fn send(press: Press) -> Self {
        Self {
            send: vec![press],
            ..Self::default()
        }
    }

    fn say(words: impl Into<String>) -> Self {
        Self {
            say: Some(words.into()),
            ..Self::default()
        }
    }

    fn reveal() -> Self {
        Self {
            reveal: true,
            ..Self::default()
        }
    }
}

/// Words for a press the state route doesn't carry yet.
fn not_here(what: &str) -> Then {
    Then::say(format!(
        "{what} isn't in this window yet: open Compass in Cellix on the server's machine"
    ))
}

/// Takes a press on Compass in a window at `here`, whose page and sidebar are its own.
pub fn take(
    hit: Hit,
    (here, compass): (&Path, &dyn Source),
    page: &mut Option<Page>,
    side: &mut Side,
) -> Then {
    take_beside(false, hit, (here, compass), page, side)
}

pub(crate) fn take_beside(
    beside: bool,
    hit: Hit,
    (here, compass): (&Path, &dyn Source),
    page: &mut Option<Page>,
    side: &mut Side,
) -> Then {
    match hit {
        Hit::Track => Then::send(Press::Track {
            research: side.research,
        }),
        Hit::TrackResearch => Then::send(Press::Track { research: true }),
        Hit::Research => {
            side.research = !side.research;
            Then::default()
        }
        Hit::PreviewBrief(root) => {
            if root != here {
                return Then::say("This workspace changed");
            }
            let research = side.research;
            let mut then = open(here.to_path_buf(), View::Brief, None, compass, page);
            if let Some(page) = page {
                page.brief.preview = true;
            }
            then.send.insert(0, Press::Preview { research });
            then
        }
        Hit::All | Hit::Back => {
            let page = page.get_or_insert_with(|| Page::all(seen(compass)));
            page.project = None;
            page.top = 0;
            Then::default()
        }
        Hit::TrackFolder(folder) => Then::send(Press::TrackFolder(folder)),
        Hit::Open(root, which, selected) => {
            let picked = selected.is_some();
            let mut then = open(root, which, selected, compass, page);
            then.reveal = picked || which == View::Runs;
            then
        }
        Hit::Confirm(root, id) => Then::send(Press::Answer {
            root,
            id,
            yes: true,
        }),
        Hit::Dismiss(root, id) => Then::send(Press::Answer {
            root,
            id,
            yes: false,
        }),
        Hit::Manage => {
            if let Some(page) = page {
                page.managing = !page.managing;
            }
            Then::default()
        }
        Hit::Untrack(root) => Then::send(Press::Untrack(root)),
        Hit::SwitchKind(root) => Then::send(Press::SwitchKind(root)),
        Hit::View(which) => {
            let Some(page) = page else {
                return Then::default();
            };
            let picked = (page.project.as_deref())
                .and_then(|root| compass.project(root))
                .and_then(view::default_event);
            if page.view != which && page.selected.is_none() {
                page.selected = picked;
            }
            let to_runs = page.view != which && which == View::Runs;
            if to_runs {
                page.runs = Default::default();
            }
            page.view = which;
            page.top = 0;
            page.review = false;
            page.asking = None;
            Then {
                reveal: to_runs,
                ..Then::default()
            }
        }
        Hit::Event(index) => {
            if let Some(page) = page {
                page.selected = Some(index);
                page.more = false;
            }
            Then::reveal()
        }
        Hit::More => {
            if let Some(page) = page {
                page.more = !page.more;
            }
            Then::reveal()
        }
        Hit::Since(since) => {
            if let Some(page) = page {
                page.since = since;
            }
            Then::default()
        }
        Hit::Row(index) => {
            if let Some(page) = page {
                page.row = (page.row != Some(index)).then_some(index);
            }
            Then::reveal()
        }
        Hit::RunPage(first) => {
            if let Some(page) = page {
                page.runs.top = Some(first);
            }
            Then::default()
        }
        Hit::RunMetric(metric) => {
            if let Some(page) = page {
                page.runs.metric = metric;
                page.runs.step = None;
            }
            Then::default()
        }
        Hit::RunList { .. } | Hit::RunChart => Then::default(),
        Hit::RunPick(..) | Hit::RunPin(_) | Hit::RunsOf(_) => {
            let Some(page) = page else {
                return Then::default();
            };
            let Some(research) = page
                .project
                .as_deref()
                .and_then(|r| compass.project(r))
                .and_then(|p| p.research.as_ref())
            else {
                return Then::default();
            };
            match hit {
                Hit::RunPick(row, first) => page.runs.pick(research, row, Some(first)),
                Hit::RunPin(row) => {
                    page.runs.pin(research, row);
                    return Then::default();
                }
                Hit::RunsOf(folder) => {
                    page.view = View::Runs;
                    page.runs = Default::default();
                    page.runs.run = Some(folder);
                    page.top = 0;
                }
                _ => unreachable!(),
            }
            Then::reveal()
        }
        Hit::Todo(words) => Then::send(Press::Todo(words)),
        Hit::PlanRun(id) => Then::send(Press::PlanRun(id)),
        Hit::Scout(root) => Then::send(Press::Scout(root)),
        Hit::CatchUp(root) => Then::send(Press::CatchUp(root)),
        Hit::CatchUpLater(root) => Then::send(Press::CatchUpLater(root)),
        Hit::CatchUpStop => Then::send(Press::CatchUpStop),
        Hit::CatchUpSend => Then::send(Press::CatchUpSend),
        Hit::AdoptHarness(root) => Then::send(Press::AdoptHarness(root)),
        Hit::Review(root) => {
            let first =
                (compass.project(&root)).and_then(|p| view::review_notes(p).first().copied());
            let then = open(root, View::Decisions, first, compass, page);
            if let Some(page) = page {
                page.review = true;
            }
            then
        }
        Hit::AskAll(yes) => {
            if let Some(page) = page {
                page.asking = Some(yes);
            }
            Then::default()
        }
        Hit::CancelAll => {
            if let Some(page) = page {
                page.asking = None;
            }
            Then::default()
        }
        Hit::Unfilter => {
            if let Some(page) = page {
                page.review = false;
                page.asking = None;
                page.top = 0;
            }
            Then::default()
        }
        Hit::BriefQuestion => {
            if let Some(page) = page {
                page.brief.typing = true;
            }
            Then::default()
        }
        Hit::BriefAsk => {
            let Some(page) = page else {
                return Then::default();
            };
            let question = page.brief.question.text().trim().to_string();
            if question.is_empty() {
                return Then::say("Write a question first");
            }
            page.brief.question = Default::default();
            page.brief.typing = false;
            Then::send(Press::Ask(question))
        }
        Hit::AnswerAll(_) => not_here("Answering every note at once"),
        Hit::CatchUpTab => not_here("The catch-up's tab"),
        Hit::ManageHarness(_) => not_here("Manage harness"),
        // The page's project's file, which the server opens in the workspace (1.38).
        Hit::OpenAt(..) | Hit::OpenArchitecture(_) => {
            let Some(root) = page.as_ref().and_then(|p| p.project.clone()) else {
                return not_here("Opening a file from here");
            };
            let (file, line, evidence) = match hit {
                Hit::OpenAt(file, line) => (file, line, false),
                Hit::OpenArchitecture(file) => (file, None, true),
                _ => unreachable!("matched above"),
            };
            let line = line.and_then(|n| u32::try_from(n).ok());
            Then::send(Press::Open {
                root,
                file,
                line,
                evidence,
            })
        }
        Hit::BriefSummarySettings => not_here("Settings"),
        Hit::BriefRefresh
        | Hit::BriefWrite
        | Hit::BriefSelect(_)
        | Hit::BriefSelectAll
        | Hit::BriefRequestSelected
        | Hit::BriefScheduleSelected
        | Hit::BriefIgnoreSelected
        | Hit::BriefExpand(_)
        | Hit::BriefCompare(_)
        | Hit::BriefShowAll
        | Hit::BriefEvidence(_)
        | Hit::BriefTodo(_)
        | Hit::BriefAction(..)
        | Hit::BriefGive(_)
        | Hit::BriefGiveMenu(_) => brief(hit, compass, page, beside),
    }
}

/// When the person last looked at each tracked project, as a page opened now counts from.
fn seen(compass: &dyn Source) -> std::collections::HashMap<PathBuf, Option<u64>> {
    (compass.tracked_folders().iter())
        .map(|t| (t.folder.clone(), compass.seen(&t.folder)))
        .collect()
}

/// A project's page opened in a view, as the frame route opens it, and the look said to the
/// server where the project is tracked.
fn open(
    root: PathBuf,
    which: View,
    selected: Option<usize>,
    compass: &dyn Source,
    page: &mut Option<Page>,
) -> Then {
    let page = page.get_or_insert_with(|| Page::all(seen(compass)));
    let picked = selected.or_else(|| compass.project(&root).and_then(view::default_event));
    page.project = Some(root.clone());
    page.view = which;
    page.selected = picked;
    page.more = false;
    page.managing = false;
    page.row = None;
    page.top = 0;
    page.review = false;
    page.asking = None;
    page.runs = Default::default();
    page.brief = Default::default();
    let tracked = (compass.tracked_folders().iter()).any(|t| t.folder == root);
    Then {
        send: if tracked {
            vec![Press::Looked(vec![root])]
        } else {
            Vec::new()
        },
        ..Then::default()
    }
}

/// A press in a project's Brief: the window's own selection and what it shows stay here, the
/// rest is sent with what was selected.
fn brief(hit: Hit, compass: &dyn Source, page: &mut Option<Page>, beside: bool) -> Then {
    let Some(page) = page else {
        return Then::default();
    };
    let Some(root) = page.project.clone() else {
        return Then::default();
    };
    let preview = page.brief.preview;
    let (project, brief) = if preview {
        let Some(report) = compass.preview(&root).and_then(|p| p.report) else {
            // A preview's Refresh reads it again before there's a report.
            return match hit {
                Hit::BriefRefresh => Then::send(Press::Brief {
                    root,
                    preview,
                    press: BriefPress::Refresh,
                }),
                _ => Then::default(),
            };
        };
        (&report.project, &report.brief)
    } else {
        let (Some(project), Some(brief)) = (compass.project(&root), compass.brief(&root)) else {
            return Then::default();
        };
        (project, brief)
    };
    let items = &brief.recommendations;
    let act = |action| match action {
        BriefAction::Request => Some(BriefAct::Request),
        BriefAction::Schedule => Some(BriefAct::Schedule),
        BriefAction::Defer => Some(BriefAct::Defer),
        BriefAction::Ignore => Some(BriefAct::Ignore),
        BriefAction::Restore => Some(BriefAct::Restore),
        BriefAction::Discuss => None,
    };
    let sent = |press| {
        Then::send(Press::Brief {
            root: root.clone(),
            preview,
            press,
        })
    };
    match hit {
        Hit::BriefRefresh => sent(BriefPress::Refresh),
        Hit::BriefWrite => sent(BriefPress::Write),
        Hit::BriefEvidence(link) => sent(BriefPress::Evidence(link)),
        Hit::BriefGive(id) => sent(BriefPress::Give(id)),
        Hit::BriefAction(id, action) => match act(action) {
            Some(act) => sent(BriefPress::Act(id, act)),
            None => not_here("Discuss"),
        },
        Hit::BriefRequestSelected | Hit::BriefScheduleSelected | Hit::BriefIgnoreSelected => {
            let act = match hit {
                Hit::BriefRequestSelected => BriefAct::Request,
                Hit::BriefScheduleSelected => BriefAct::Schedule,
                _ => BriefAct::Ignore,
            };
            let picked = page.brief.selected.values().cloned().collect();
            page.brief.selected.clear();
            sent(BriefPress::Selected(act, picked))
        }
        Hit::BriefSelect(id) => {
            if let Some(rec) = items.iter().find(|r| r.id == id)
                && !project.brief_states.contains_key(&id)
                && page.brief.selected.remove(&id).as_ref() != Some(rec)
            {
                page.brief.selected.insert(id, rec.clone());
            }
            Then::default()
        }
        Hit::BriefSelectAll => {
            let all: BTreeMap<_, _> = (items.iter())
                .filter(|rec| !project.brief_states.contains_key(&rec.id))
                .filter(|rec| !(beside && view::says_a_need(rec)))
                .map(|rec| (rec.id.clone(), rec.clone()))
                .collect();
            if all == page.brief.selected {
                page.brief.selected.clear();
            } else {
                page.brief.selected = all;
                page.brief.show_all = true;
            }
            Then::default()
        }
        Hit::BriefCompare(pick) => {
            page.brief.comparison = pick;
            Then::default()
        }
        Hit::BriefShowAll => {
            page.brief.show_all = !page.brief.show_all;
            Then::default()
        }
        Hit::BriefExpand(id) => {
            page.brief.expanded = (page.brief.expanded.as_ref() != Some(&id)).then_some(id);
            Then::reveal()
        }
        Hit::BriefTodo(_) => not_here("A recommendation's to-do"),
        Hit::BriefGiveMenu(id) => Then {
            give_menu: Some((root.clone(), preview, id)),
            ..Then::default()
        },
        _ => Then::default(),
    }
}

/// Several spots may belong to a single button. Visit it once.
pub fn tab(page: &mut Page, hits: impl Iterator<Item = Hit>, reverse: bool) {
    let mut available = Vec::new();
    for hit in hits.filter(|hit| {
        matches!(
            hit,
            Hit::View(_)
                | Hit::BriefRefresh
                | Hit::BriefWrite
                | Hit::BriefEvidence(_)
                | Hit::BriefTodo(_)
                | Hit::BriefAction(..)
                | Hit::BriefSelect(_)
                | Hit::BriefCompare(_)
                | Hit::BriefExpand(_)
                | Hit::BriefSelectAll
                | Hit::BriefScheduleSelected
                | Hit::BriefRequestSelected
                | Hit::BriefIgnoreSelected
                | Hit::BriefShowAll
                | Hit::BriefSummarySettings
                | Hit::BriefQuestion
                | Hit::BriefAsk
        )
    }) {
        if !available.contains(&hit) {
            available.push(hit);
        }
    }
    if !available.is_empty() {
        let current = available
            .iter()
            .position(|hit| Some(hit) == page.brief.focus.as_ref());
        let next = if reverse {
            current
                .unwrap_or(0)
                .checked_sub(1)
                .unwrap_or(available.len() - 1)
        } else {
            current.map_or(0, |i| (i + 1) % available.len())
        };
        page.brief.focus = Some(available[next].clone());
    }
}
