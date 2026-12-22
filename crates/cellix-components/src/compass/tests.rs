use std::collections::HashMap;
use std::path::PathBuf;

use cellix_render::{CellMeasure, Grid, Rect, Style};
use cellix_wire::compass::{
    CatchUps, Kind, Need, NeedKind, Project, Shown, Source as Said, SourceKind, Status, TodoCount,
    Tracked,
};

use super::Replica;
use super::view::{self, Hit, Page, Side, View};
use crate::theme::Theme;

/// A tracked project as the server sends it: one thing needs the person.
pub(crate) fn shown() -> (Shown, PathBuf) {
    let root = PathBuf::from("/work/sync");
    let project = Project {
        root: root.clone(),
        name: "sync".into(),
        kind: Kind::Product,
        status: Status::Quiet { days: 3 },
        where_it_stands: "Released 0.2.0: sync works offline.".into(),
        stands_read: true,
        needs_you: vec![Need {
            kind: NeedKind::Confirm,
            title: "claude noted, for your yes: sync over SSH.".into(),
            id: "9cf10d60160".into(),
            at: 1_797_701_509_752,
            source: Said::new(SourceKind::Note, "9cf10d60160"),
        }],
        events: Vec::new(),
        releases: Vec::new(),
        decisions: Vec::new(),
        last_commit: Some(1_795_953_600_000),
        activity_by_day: Vec::new(),
        side_paths: Vec::new(),
        todos: TodoCount { open: 2, urgent: 1 },
        brief_states: Default::default(),
        brief_synthesis: None,
        asked: Vec::new(),
        flags: Vec::new(),
        research: None,
        harness: None,
        engineering: Default::default(),
        catch_ups: CatchUps::default(),
        commit_times: vec![1_795_953_600_000],
    };
    let tracked = Tracked::new(root.clone(), Kind::Product);
    let shown = Shown {
        projects: vec![project],
        tracked: vec![tracked.clone()],
        folders: vec![(root.clone(), Some(tracked))],
        fresh: true,
        last_read: Some(1_797_701_510_000),
        ..Shown::default()
    };
    (shown, root)
}

/// Compass's views draw in this crate, from a replica of what a server sent, with nothing of
/// the machine they're drawn on: a state window draws them as the window that reads projects
/// itself does (#115 step 5, b2).
#[test]
fn compass_draws_here_from_what_a_server_sent() {
    let (shown, root) = shown();
    let replica = Replica::new(shown);
    let theme = Theme::default();
    let look = (None, &theme, &CellMeasure as &dyn cellix_render::Measure);

    let mut side = Grid::new(44, 40, Style::default());
    let spots = view::side(
        Some(&mut side),
        Rect::new(0, 0, 44, 40),
        (&replica, &root, &Side::default()),
        look,
    );
    let text = side.text();
    assert!(text.contains("THIS PROJECT"), "{text}");
    assert!(text.contains("sync"), "{text}");
    assert!(
        spots
            .iter()
            .any(|(_, hit)| matches!(hit, Hit::Open(r, ..) if *r == root)),
        "the sidebar opens the project's page: {spots:?}"
    );

    let page = Page {
        project: Some(root.clone()),
        view: View::Map,
        ..Page::all(HashMap::new())
    };
    let mut whole = Grid::new(140, 50, Style::default());
    view::page(
        Some(&mut whole),
        Rect::new(0, 0, 140, 50),
        (&replica, &page, &root, false),
        look,
    );
    let text = whole.text();
    assert!(text.contains("Released 0.2.0"), "{text}");
    assert!(text.contains("Quiet for 3 days"), "{text}");
}

pub(crate) fn recommendation(id: &str) -> cellix_wire::compass::brief::Recommendation {
    cellix_wire::compass::brief::Recommendation {
        id: id.into(),
        title: format!("Do {id}"),
        reason: "Because.".into(),
        evidence: vec!["docs/PLAN.md".into()],
        benefit: "It helps.".into(),
        priority: "high".into(),
        effort: None,
        dependencies: Vec::new(),
        acceptance: Vec::new(),
        status: "open".into(),
    }
}

/// A press on Compass in a state window: what's the window's own (the page, the sidebar, a
/// selection) changes there, what acts on the workspace is sent as `Press`es with what it
/// needs, and what this route doesn't carry yet is said, never dropped.
#[test]
fn a_press_on_compass_changes_the_windows_page_or_is_sent_to_the_server() {
    use super::press::take;
    use cellix_wire::compass::{BriefAct, BriefPress, Press, brief::Brief};

    let (mut shown, root) = shown();
    shown.seen = vec![(root.clone(), 1_797_000_000_000)];
    shown.briefs = vec![(
        root.clone(),
        Brief {
            recommendations: vec![recommendation("a"), recommendation("b")],
            ..Brief::default()
        },
    )];
    let replica = Replica::new(shown);
    let mut page = None;
    let mut side = Side::default();
    let here = (root.as_path(), &replica as &dyn super::Source);

    // The sidebar's research box is the window's own, and Track sends what it says.
    assert_eq!(take(Hit::Research, here, &mut page, &mut side).send, []);
    assert_eq!(
        take(Hit::Track, here, &mut page, &mut side).send,
        [Press::Track { research: true }]
    );

    // Opening a tracked project's page is the window's, and the look is the server's.
    let then = take(
        Hit::Open(root.clone(), View::Brief, None),
        here,
        &mut page,
        &mut side,
    );
    assert_eq!(then.send, [Press::Looked(vec![root.clone()])]);
    let opened = page.as_ref().expect("the page opened");
    assert_eq!(opened.project.as_deref(), Some(root.as_path()));
    assert_eq!(
        opened.seen_before.get(&root),
        Some(&Some(1_797_000_000_000))
    );

    // Picking a recommendation stays here; acting on the picks sends them, and clears them.
    take(Hit::BriefSelect("b".into()), here, &mut page, &mut side);
    let then = take(Hit::BriefRequestSelected, here, &mut page, &mut side);
    assert_eq!(
        then.send,
        [Press::Brief {
            root: root.clone(),
            preview: false,
            press: BriefPress::Selected(BriefAct::Request, vec![recommendation("b")]),
        }]
    );
    assert!(page.as_ref().unwrap().brief.selected.is_empty());

    // Changing the view is the window's; answering a note is the server's.
    take(Hit::View(View::Map), here, &mut page, &mut side);
    assert_eq!(page.as_ref().unwrap().view, View::Map);
    assert_eq!(
        take(
            Hit::Confirm(root.clone(), "n1".into()),
            here,
            &mut page,
            &mut side
        )
        .send,
        [Press::Answer {
            root: root.clone(),
            id: "n1".into(),
            yes: true,
        }]
    );

    // A project's file is the server's to open, from the page's project (1.38).
    assert_eq!(
        take(
            Hit::OpenAt("docs/PLAN.md".into(), Some(4)),
            here,
            &mut page,
            &mut side
        )
        .send,
        [Press::Open {
            root: root.clone(),
            file: "docs/PLAN.md".into(),
            line: Some(4),
            evidence: false,
        }]
    );
    assert_eq!(
        take(
            Hit::OpenArchitecture("src/sync.rs:18".into()),
            here,
            &mut page,
            &mut side
        )
        .send,
        [Press::Open {
            root: root.clone(),
            file: "src/sync.rs:18".into(),
            line: None,
            evidence: true,
        }]
    );

    // What isn't carried yet says so.
    let then = take(Hit::ManageHarness(root.clone()), here, &mut page, &mut side);
    assert!(then.send.is_empty());
    assert!(
        then.say
            .is_some_and(|s| s.contains("isn't in this window yet"))
    );

    // Back is All projects, on the same page.
    take(Hit::Back, here, &mut page, &mut side);
    assert_eq!(page.as_ref().unwrap().project, None);
}
