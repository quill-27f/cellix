//! What a press on a notification brings forward: the tab it came from, or none. Never another
//! agent's, whatever its name: closing the one that came up closed the wrong agent (#365).

use std::collections::HashMap;
use std::time::Instant;

use cellix_agent::{AgentEvent, AgentState, Request};

use super::App;
use crate::clash::{self, Around, Open};
use crate::dock::Front;
use crate::inbox::{ASKED_IN_CARD, Kind, TAB_GONE, TAB_UNKNOWN, Target, Waiting};

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(dir.path().to_path_buf(), (150, 44));
    (dir, app)
}

/// Its agent finished a turn, as its hooks say.
fn finishes(app: &mut App, session: &str) {
    app.serve(Request::Agent(AgentEvent {
        session: session.into(),
        agent: "Claude Code".into(),
        state: AgentState::Idle,
        detail: "Finished".into(),
        folder: app.workspace.root().display().to_string(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
}

/// The button on the row of `key`, as the list has it.
fn button(app: &App, key: &str) -> &'static str {
    let rows = app.inbox_listed();
    let row = rows.iter().find(|row| row.item.key == key);
    row.unwrap_or_else(|| panic!("{key} isn't listed: {rows:?}"))
        .item
        .action()
}

/// The tab at `index` in front, without the keyboard, so that whatever a press brings forward
/// shows.
fn stands(app: &mut App, index: usize) {
    app.dock.open = true;
    app.dock.front = Front::Session;
    app.dock.active = Some(index);
    app.dock.focused = false;
    app.message.borrow_mut().clear();
}

/// A turn that finished in a tab closed since lists the agents, though another agent of the same
/// name runs, started before it or after; while its tab was open, its row went there.
#[test]
fn a_finished_row_never_brings_a_namesakes_tab_forward() {
    for other_first in [true, false] {
        let (_dir, mut app) = app();
        if other_first {
            app.tab_for("Claude Code", "other");
        }
        let own = app.tab_for("Claude Code", "own");
        finishes(&mut app, "own");
        assert_eq!(button(&app, "done:own"), "Show Session");
        assert!(app.dock.close(own), "its tab closes");
        if !other_first {
            app.tab_for("Claude Code", "other");
        }
        assert_eq!(app.dock.sessions.len(), 1, "the namesake alone");
        stands(&mut app, 0);
        assert_eq!(button(&app, "done:own"), "Show Agents");
        app.attend("done:own");
        assert_eq!(app.dock.front, Front::Agents, "other first: {other_first}");
        assert!(!app.dock.focused, "the namesake took the keyboard");
        assert_eq!(app.message.borrow().as_str(), TAB_GONE);
    }
}

/// The next look finds the tabs at each pair of indexes listening on the port beside it.
fn meet(app: &mut App, met: &[(usize, usize, u16)]) {
    let tabs = app.clash_tabs();
    let trees: Vec<Vec<u32>> = tabs.iter().map(|tab| vec![tab.pid]).collect();
    let mut open: HashMap<u32, Vec<Open>> = HashMap::new();
    for &(one, other, port) in met {
        for index in [one, other] {
            let listens = open.entry(tabs[index].pid).or_default();
            listens.push(Open::Listen(port));
        }
    }
    let around = Around {
        home: None,
        states: Vec::new(),
        project: &|| None,
        ignored: &|_, _| Vec::new(),
        runs: &|_| None,
    };
    let found = clash::clashes(&tabs, &trees, &HashMap::new(), &open, &around);
    app.take_clashes(found);
}

/// Two that meet on a port are called what their tabs are, a name the person gave one or a
/// number after it: its row goes to the very tab that wants the port, not to the first agent,
/// and to none once that has closed. Nor to one whose session reads like the port's own key.
#[test]
fn a_clash_goes_to_its_own_tab_renamed_or_numbered() {
    let (_dir, mut app) = app();
    for session in ["port:3001", "two", "three"] {
        app.tab_for("Codex", session);
    }
    app.dock.sessions[1].renamed = Some("Builder".into());
    let tabs = app.clash_tabs();
    let names: Vec<&str> = tabs.iter().map(|tab| tab.name.as_str()).collect();
    assert_eq!(names, ["Codex", "Builder", "Codex (2)"]);
    // The first meets each of the others, on a port of their own.
    meet(&mut app, &[(0, 1, 3001), (0, 2, 3002)]);
    for (key, own) in [("clash:port:3001", 1), ("clash:port:3002", 2)] {
        stands(&mut app, 0);
        assert_eq!(button(&app, key), "Go to Tab");
        app.attend(key);
        assert_eq!(
            (app.dock.front, app.dock.active),
            (Front::Session, Some(own)),
            "{key}"
        );
    }
    assert!(app.dock.close(2), "the numbered one closes");
    stands(&mut app, 0);
    assert_eq!(button(&app, "clash:port:3002"), "Show Agents");
    app.attend("clash:port:3002");
    assert_eq!(app.dock.front, Front::Agents);
    assert_eq!(app.message.borrow().as_str(), TAB_GONE);
}

/// One lets go of a port and stays open, and a third takes it before the next look: that's
/// another clash, whose row goes to the third, as a new one does. The same two found again, one
/// renamed since, is the same clash and its row stays as it was.
#[test]
fn a_clash_another_tab_takes_over_goes_to_that_tab() {
    let (_dir, mut app) = app();
    for session in ["one", "two", "three"] {
        app.tab_for("Codex", session);
    }
    let key = "clash:port:3001";
    let row = |app: &App| {
        let mut rows = app.inbox.items.iter().filter(|w| w.key == key);
        let row = rows.next().expect("its row").clone();
        assert!(rows.next().is_none(), "one row for the port");
        row
    };
    meet(&mut app, &[(0, 1, 3001)]);
    let first = row(&app);
    app.dock.sessions[1].renamed = Some("Builder".into());
    meet(&mut app, &[(0, 1, 3001)]);
    let again = row(&app);
    assert_eq!(
        (again.occurrence, &again.title),
        (first.occurrence, &first.title),
        "the same two"
    );
    meet(&mut app, &[(0, 2, 3001)]);
    let taken = row(&app);
    assert_ne!(taken.occurrence, first.occurrence, "another clash");
    // Numbered anew as the second was renamed, the third is called what that one was.
    assert_eq!(taken.title, first.title, "its words alone don't tell");
    stands(&mut app, 0);
    app.attend(key);
    assert_eq!(app.dock.active, Some(2), "the one that has the port now");
}

/// A wish to start another whose agent has no tab that's known brings none forward and never
/// says one closed: its card asks. Behind another card, the words that say so stand. Where its
/// agent is known by its name among agents, its tab comes forward.
#[test]
fn a_wish_to_start_without_a_known_tab_keeps_to_its_card() {
    let (dir, mut app) = app();
    // Its session reads like the first wish's own key: it's no word of which tab asks.
    app.tab_for("Claude Code", "first#1");
    app.team_member_for_test("builder", None);
    // Cellix names the first itself, and never two alike.
    assert_ne!(app.dock.sessions[0].called(), Some("builder"));
    app.team.remote = true;
    let wishes = [
        ("first", 1, None),
        ("second", 2, None),
        ("third", 3, Some("builder")),
    ];
    for (name, card, caller) in wishes {
        let start = crate::team_core::Start {
            name: name.into(),
            kind: "codex".into(),
            program: vec!["codex".into()],
            folder: dir.path().to_path_buf(),
            task: None,
            task_arg: false,
            parent: None,
            outlive: false,
            by: "Claude Code".into(),
            tab: None,
            place: None,
            env: Vec::new(),
            role: None,
            note: None,
        };
        app.broker_note(cellix_agent::route::Note::Consent {
            key: format!("start:{name}#{card}"),
            title: format!("wants to start {name}"),
            detail: String::new(),
            session: "Claude Code".into(),
            caller: caller.map(String::from),
            start: serde_json::to_value(&start).unwrap(),
        });
    }
    let behind = "Another question comes first";
    for (key, tab, says) in [
        ("start:first#1", 0, ASKED_IN_CARD),
        ("start:second#2", 0, behind),
        ("start:third#3", 1, behind),
    ] {
        stands(&mut app, 0);
        assert_eq!(button(&app, key), "Show Question");
        app.attend(key);
        assert_eq!(
            (app.dock.front, app.dock.active),
            (Front::Session, Some(tab)),
            "{key}"
        );
        let said = app.message.borrow().clone();
        assert!(said.starts_with(says), "{key}: {said:?}");
    }
}

/// No row brings forward an agent it isn't known to come from, of its name or not, whichever
/// kind of news it is, and its button never says that it goes to a tab.
#[test]
fn no_row_brings_forward_an_agent_it_isnt_known_to_come_from() {
    let (_dir, mut app) = app();
    app.tab_for("Codex", "first");
    app.tab_for("Claude Code", "second");
    let rows = [
        ("ask:gone", Kind::Permission, TAB_UNKNOWN),
        ("ask:tab:tab-none", Kind::Question, TAB_GONE),
        ("ask:program:tab-none", Kind::Question, TAB_GONE),
        ("done:gone", Kind::Finished, TAB_UNKNOWN),
        ("compacting:gone", Kind::Context, TAB_UNKNOWN),
        ("context:tab-none", Kind::Context, TAB_GONE),
        ("clash:port:3000", Kind::Clash, TAB_UNKNOWN),
        ("clash:file:/tmp/shop.sqlite", Kind::Clash, TAB_UNKNOWN),
        ("start:helper#1", Kind::Permission, ASKED_IN_CARD),
        ("runs:1", Kind::Finished, "News"),
        ("ended:1", Kind::Finished, "News"),
        ("stopped-since:1-2", Kind::Finished, TAB_GONE),
        // A notebook is what it opens, and this one's isn't known.
        ("kernel:7", Kind::Finished, crate::inbox::GONE),
    ];
    for (key, kind, says) in rows {
        app.inbox.note(Waiting {
            occurrence: 0,
            kind,
            key: key.into(),
            title: "News".into(),
            detail: String::new(),
            since: Instant::now(),
            target: Target::Session("Claude Code".into()),
        });
        stands(&mut app, 1);
        let button = button(&app, key);
        assert!(
            [
                "Show Agents",
                "Show Question",
                "Show to Resume",
                "Open Notebook"
            ]
            .contains(&button),
            "{key}: {button}"
        );
        app.attend(key);
        assert!(!app.dock.focused, "{key} gave an agent the keyboard");
        assert_eq!(app.dock.active, Some(1), "{key} changed the tab in front");
        let lists = !key.starts_with("start:") && !key.starts_with("kernel:");
        assert_eq!(app.dock.front == Front::Agents, lists, "{key}");
        let said = app.message.borrow().clone();
        assert!(said.starts_with(says), "{key}: {said:?}");
        app.inbox.drop_key(key);
    }
}

/// An agent that has stopped since the person stopped it goes to its own card, which resumes it,
/// never to one of its name that runs, before it in the row of tabs or after; and with its card
/// closed the agents are listed.
#[test]
#[cfg(unix)]
fn a_row_of_one_stopped_since_goes_to_its_own_card() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut app) = app();
    let folder = crate::hold::folder_of(dir.path());
    let aside = folder.join("stopped");
    std::fs::create_dir_all(&aside).unwrap();
    for at in [&folder, &aside] {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    app.tab_for("Codex", "before");
    let job = serde_json::json!({
        "name": "Codex", "argv": ["codex"], "env": [],
        "folder": dir.path(), "size": [80, 24], "pixels": [0, 0], "member": null,
    });
    std::fs::write(aside.join("1-1.json"), job.to_string()).unwrap();
    std::fs::write(aside.join("1-1.quit"), "").unwrap();
    app.recover_stopped(&folder);
    app.tab_for("Codex", "after");
    let mut sessions = app.dock.sessions.iter();
    let card = sessions.position(|s| s.stopped.is_some()).expect("a card");
    assert_eq!((card, app.dock.sessions.len()), (1, 3), "between the two");
    let key = "stopped-since:1-1";
    let note = |app: &mut App| {
        app.inbox.note(Waiting {
            occurrence: 0,
            kind: Kind::Finished,
            key: key.into(),
            title: "Codex has stopped".into(),
            detail: String::new(),
            since: Instant::now(),
            target: Target::Session(String::new()),
        });
    };
    for front in [0, 2] {
        note(&mut app);
        stands(&mut app, front);
        assert_eq!(button(&app, key), "Show to Resume");
        app.attend(key);
        let shown = (app.dock.front, app.dock.active);
        assert_eq!(shown, (Front::Session, Some(card)), "from {front}");
    }
    assert!(app.dock.close(card), "its card closes");
    note(&mut app);
    stands(&mut app, 0);
    app.attend(key);
    assert_eq!(app.dock.front, Front::Agents);
    assert!(!app.dock.focused, "a namesake took the keyboard");
    assert_eq!(app.message.borrow().as_str(), TAB_GONE);
    let _ = std::fs::remove_dir_all(&folder);
}
