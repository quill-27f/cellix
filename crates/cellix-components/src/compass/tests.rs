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
fn shown() -> (Shown, PathBuf) {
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
