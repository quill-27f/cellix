//! Frame tests inspect the App page, hits and overlay. Drive the corresponding
//! state window through its rendered controls and check the window's own form.
use super::*;
use cellix_input::{Key, KeyEvent};

pub(super) fn page(app: &App) -> crate::compass_view::Page {
    app.route
        .window(|w| w.compass.page.clone())
        .flatten()
        .expect("Compass page")
}

#[test]
fn state_compass_brief_opens_requested_work_in_the_native_todo_editor() {
    use cellix_review::todos;
    let dir = project();
    agent_note(dir.path(), "Review the proposed sync policy");
    let mut app = App::new(dir.path().to_path_buf(), (170, 54));
    app.route.set(true);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    // The note's recommendation is the sidebar's card's to answer while it's beside the
    // Brief: put away, the Brief has it.
    app.run(Command::ToggleSidebar);
    let grid = until(&mut app, "showed recommendations", |t| {
        t.contains("Give to")
    });
    let root = page(&app).project.unwrap();
    let rec = app.compass.briefs[&root].recommendations[0].clone();
    let id = format!("brief-{}", rec.id);
    // A work request made in another client is already in the authoritative To-do
    // log when the person refreshes. Opening it reuses that ID and existing editor.
    todos::add_as(
        &root,
        &id,
        todos::New {
            text: &rec.title,
            source: "compass-brief",
            ..Default::default()
        },
    )
    .unwrap();
    click(&mut app, place(&grid, "Refresh", true));
    let grid = until(&mut app, "showed the linked work", |t| {
        t.contains("Awaiting approval") && t.contains("Open To-do")
    });
    click(&mut app, place(&grid, "Open To-do", true));

    let form = app
        .route
        .window(|w| {
            w.todo_form()
                .map(|form| (form.id.clone(), form.opened_title.clone()))
        })
        .flatten();
    assert_eq!(form, Some((Some(id), rec.title)), "{}", screen(&app).text());
    assert_eq!(todos::list(&root).len(), 1);
}

fn contract() -> (TempDir, App, Grid) {
    let dir = project();
    agent_note(dir.path(), "Review the proposed sync policy");
    let proposal =
        crate::harness::preview("Ship offline sync", &["engineering"], &[], None).unwrap();
    crate::harness::save(dir.path(), &proposal).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (180, 70));
    app.route.set(true);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "showed recommendations", |t| {
        t.contains("Define a measurable outcome")
    });
    (dir, app, grid)
}

fn expand(app: &mut App, grid: &Grid) -> Grid {
    let (_, y) = place(grid, "Define a measurable outcome", false);
    let (x, y) = (y..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("More")?;
            assert!(row.contains("Give to"), "{row}");
            Some((row[..at].chars().count() as u16, y))
        })
        .expect("Give to and More on one line");
    click(app, (x + 1, y));
    until(app, "expanded the recommendation", |t| {
        t.contains("Acceptance criteria")
    })
}

#[test]
fn state_compass_brief_selects_one_recommendation_and_hides_the_sidebars_cards() {
    let (_dir, mut app, grid) = contract();
    let text = grid.text();
    for want in ["Yes, record it", "Catch up on this"] {
        assert!(text.contains(want), "{text}");
    }
    for gone in [
        "Review the project note",
        "Catch up with an agent",
        "Not useful",
        "Discuss",
    ] {
        assert!(!text.contains(gone), "{text}");
    }
    let (x, y) = place(&grid, "Define a measurable outcome", false);
    let row = grid.row_text(y);
    let before: String = row.chars().take(x as usize).collect();
    assert!(before.trim_end().ends_with('☐'), "{row}");
    let pick = (before.trim_end().chars().count() as u16 - 1, y);
    click(&mut app, pick);
    let grid = screen(&app);
    assert!(
        grid.text().contains("Add as to-dos (1)") && grid.row_text(y).contains('☑'),
        "{}",
        grid.text()
    );
    click(&mut app, pick);
    let grid = screen(&app);
    let text = expand(&mut app, &grid).text();
    for want in [
        "Less",
        "Add as a to-do",
        "Not now",
        "Not useful",
        "Discuss",
        "hides it for 7 days",
        "hides it until its",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    app.run(Command::ToggleSidebar);
    until(&mut app, "showed the hidden cards", |t| {
        t.contains("Review the project note") && t.contains("Catch up with an agent")
    });
}

#[test]
fn state_compass_brief_tabs_past_evidence_and_discusses_the_displayed_recommendation() {
    use crate::compass_view::{BriefAction, Hit};
    let (dir, mut app, grid) = contract();
    click(&mut app, place(&grid, "Select all", true));
    let selected = page(&app).brief.selected;
    assert!(!selected.is_empty());
    let rec = selected
        .values()
        .find(|r| r.title == "Define a measurable outcome")
        .unwrap();
    let grid = screen(&app);
    assert!(
        grid.text()
            .contains(&format!("Add as to-dos ({})", selected.len()))
    );
    let grid = expand(&mut app, &grid);
    assert!(grid.text().contains("harness.json"), "{}", grid.text());
    let target = Hit::BriefAction(rec.id.clone(), BriefAction::Discuss);
    for _ in 0..100 {
        app.handle(Event::Key(KeyEvent::plain(Key::Tab)));
        if page(&app).brief.focus.as_ref() == Some(&target) {
            break;
        }
    }
    assert_eq!(page(&app).brief.focus, Some(target));
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert_eq!(
        app.route.window(|w| w.comment_draft() == Some("")),
        Some(true),
        "{}",
        screen(&app).text()
    );
    for c in "Check the outcome".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    let draft = screen(&app).text();
    assert!(
        draft.contains("Check the outcome") && !draft.contains("Original gone"),
        "{draft}"
    );
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert!(
        app.threads.iter().any(|t| t.selection
            == format!("Compass recommendation {}\n{}", rec.id, rec.title)
            && t.text == "Check the outcome"
            && !t.asked),
        "{}",
        screen(&app).text()
    );
    assert!(cellix_review::todos::list(dir.path()).is_empty());
}

#[test]
fn state_compass_brief_opens_its_evidence_in_the_asking_window() {
    let (_dir, mut app, grid) = contract();
    let grid = expand(&mut app, &grid);
    click(&mut app, place(&grid, "harness.json", true));
    let id = app.route.window(|w| w.active()).flatten().unwrap();
    assert!(
        app.editors.iter().any(|e| e.object == id
            && e.buffer
                .path()
                .is_some_and(|p| p.ends_with(crate::harness::FILE_NAME))),
        "{}",
        screen(&app).text()
    );
}

#[test]
#[cfg(unix)]
fn state_compass_keeps_a_refused_question_in_the_box_until_its_accepted() {
    let (dir, mut app) = catch_up_project((170, 60));
    app.route.set(true);
    let agent = app
        .side_path
        .replace(dir.path().join("no-agent").into_os_string());
    app.run(Command::CompassTrack);
    until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    app.run(Command::CompassAsk);
    until(&mut app, "offered the box", |t| {
        t.contains("Where are we on")
    });
    let question = "What changed in sync?";
    for c in question.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    let typed = screen(&app);
    let (_, y) = place(&typed, question, false);
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    let refused = screen(&app);
    assert!(
        refused.row_text(y).contains(question) && foot(&refused).contains("Asking needs an agent"),
        "{}",
        refused.text()
    );
    assert!(cellix_review::compass_ask::asked(&model::load(dir.path())).is_empty());
    app.side_path = agent;
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    let accepted = until(&mut app, "cleared the box after accepting", |t| {
        t.contains("Where are we on") && t.contains("is answering")
    });
    assert!(
        !accepted.row_text(y).contains(question),
        "{}",
        accepted.text()
    );
    let saved = cellix_review::compass_ask::asked(&model::load(dir.path()));
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].question, question);
}

fn tracked(size: (u16, u16)) -> (TempDir, Workspaces) {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut spaces = window(dir.path(), size);
    spaces.app_mut().route.set(true);
    spaces.app_mut().run(Command::CompassTrack);
    window_until(&mut spaces, "read the project", |t| {
        t.contains("1 needs you")
    });
    (dir, spaces)
}

#[test]
fn state_compass_opens_a_projects_map_from_its_row_and_shows_the_mark_pressed() {
    let (_dir, mut spaces) = tracked((170, 50));
    spaces.app_mut().run(Command::CompassAllProjects);
    let grid = window_until(&mut spaces, "opened all projects", |t| {
        t.contains("WHERE EACH ONE IS")
    });
    press(&mut spaces, place(&grid, "Fix the sync retry loop.", true));
    assert!(spaces.layer.is_none());
    let app = spaces.app_mut();
    let grid = until(app, "opened the project beside its sidebar", |t| {
        t.contains("THIS PROJECT") && t.contains("Project brief")
    });
    click(app, place(&grid, "Map", true));
    let grid = screen(app);
    for want in [
        "Press a mark to read it.",
        "Releases",
        "Side paths",
        "Change of plan",
        "Plan changed: sync goes over HTTP.",
        "SSH keys are a hurdle for most people.",
        "you haven't said yes",
    ] {
        assert!(grid.text().contains(want), "{want}: {}", grid.text());
    }
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("Decisions ") && grid.row_text(*y).contains('●'))
        .unwrap();
    let row = grid.row_text(y);
    let x = row[..row.find('●').unwrap()].chars().count() as u16;
    click(app, (x, y));
    let grid = screen(app);
    assert!(
        grid.text().contains("Decided: Use SQLite.")
            && grid.text().contains("One file is enough for one person.")
    );
    assert!(!grid.text().contains("you haven't said yes"));
    click(app, place(&grid, "More detail", false));
    let text = screen(app).text();
    assert!(
        text.contains("Decision file") && text.contains("docs/DECISIONS.md D1"),
        "{text}"
    );
}

#[test]
fn state_compass_opens_the_notification_in_its_workspace() {
    use cellix_agent::{AgentEvent, AgentState, Request};
    let (dir, mut spaces) = tracked((170, 50));
    let grid = window_screen(&spaces);
    let y = spaces.app().size().1 - 1;
    assert!(grid.row_text(y).contains("1 needs you"));
    assert_eq!(crate::inbox::count(&spaces.app().inbox_listed()), 1);
    let (at, _) = place(&grid, "◬", true);
    assert_eq!(
        spaces.app().route.window(|w| w.foot_at(at, y)),
        Some(Some(cellix_components::state::window::FootItem::Bell)),
        "{}",
        grid.row_text(y)
    );
    press(&mut spaces, (at, y));
    assert_eq!(
        spaces.layer.as_ref().map(|l| l.tab),
        Some(Tab::Notifications)
    );
    let grid = window_until(&mut spaces, "showed the notification", |t| {
        t.contains("claude noted, for your yes")
    });
    for text in [
        "Needs you 1",
        "NEEDS YOU",
        &dir.path().file_name().unwrap().to_string_lossy(),
    ] {
        assert!(grid.text().contains(text), "{}", grid.text());
    }
    let (x, row) = place(&grid, "claude noted, for your yes", false);
    spaces.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x,
        y: row,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(row) + 0.5,
        mods: Mods::default(),
    }));
    let lit = window_screen(&spaces).row_text(row);
    assert!(
        lit.contains("Open in Compass") && !lit.contains('×'),
        "{lit}"
    );
    press(&mut spaces, (x, row));
    assert!(spaces.layer.is_none());
    window_until(&mut spaces, "opened its Brief", |t| {
        t.contains("Project brief")
    });
    assert!(page(spaces.app()).project.is_some());

    // An agent asks: the bell counts it with Compass's, and the bar's two items say whose
    // each is.
    let app = spaces.app_mut();
    app.tab_for("Claude Code", "s1");
    app.serve(Request::Agent(AgentEvent {
        session: "s1".into(),
        agent: "Claude Code".into(),
        state: AgentState::NeedsYou,
        detail: "Claude Code asks to run cargo publish".into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
    spaces.poll();
    let grid = window_screen(&spaces);
    let row = grid.row_text(y);
    assert!(row.contains("An agent needs you (1)"), "{row}");
    assert!(row.contains("1 needs you"), "{row}");
    assert!(row.contains("◬ 2"), "{row}");
    assert_eq!(crate::inbox::count(&spaces.app().inbox_listed()), 2);
}

#[test]
fn state_compass_desktop_management_and_timeline_open_the_tracked_brief() {
    let (_dir, mut spaces) = tracked((170, 50));
    spaces.app_mut().use_desktop("dark".into());
    spaces.desktop_projects(true);
    let grid = window_screen(&spaces);
    for label in [
        "All projects",
        "1 project tracked",
        "Manage",
        "SINCE YOU LAST LOOKED",
        "WHERE EACH ONE IS",
        "Today",
        "Fix the sync retry loop.",
    ] {
        assert!(grid.text().contains(label), "{label}: {}", grid.text());
    }
    assert!(!grid.row_text(0).contains("Workspaces"));
    press(&mut spaces, place(&grid, "Manage", true));
    assert!(spaces.layer.as_ref().unwrap().page.managing);
    spaces.desktop_projects(false);
    assert!(spaces.layer.is_none());
    spaces.desktop_projects(true);
    let grid = window_screen(&spaces);
    press(&mut spaces, place(&grid, "Fix the sync retry loop.", true));
    assert!(spaces.layer.is_none());
    assert_eq!(spaces.list.len(), 1);
    assert!(page(spaces.app()).project.is_some());
}

#[test]
fn state_compass_chart_moves_with_its_page_and_keeps_the_held_step() {
    let dir = research_project();
    let history = dir.path().join("runs/a-tiger/history.jsonl");
    let samples: String = [1., 0.8, 0.7, 0.6, 0.5]
        .into_iter()
        .enumerate()
        .map(|(i, value)| format!("{{\"step\":{},\"metrics\":{{\"loss\":{value}}}}}\n", i + 1))
        .collect();
    fs::write(history, samples).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (170, 40));
    app.route.set(true);
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the chart", |t| t.contains("Step 5 · loss 0.5"));
    // Exercise the same off-screen positions as the frame test, beyond the
    // wheel limit, with the series received by the actual window.
    let mut shown = page(&app);
    let root = shown.project.clone().unwrap();
    let replica = app.compass.replica(&[root.as_path()]);
    let mut at = |top| {
        let mut grid = Grid::new(170, 40, app.background());
        shown.top = top;
        crate::compass_view::page(
            Some(&mut grid),
            cellix_render::Rect::new(0, 1, 170, 38),
            (&replica, &shown, &root, false),
            (None, &app.view.theme, &*app.view.measure),
        );
        grid
    };
    let last = |g: &Grid| {
        (0..g.width())
            .rev()
            .find_map(|x| (0..g.height()).rev().find(|&y| g.cell(x, y).symbol == "█"))
    };
    assert_eq!(last(&at(0)).unwrap() - last(&at(10)).unwrap(), 10);
    let foot = at(14);
    assert!(
        foot.text().contains("Step 5 · loss 0.5") && last(&foot).is_some(),
        "{}",
        foot.text()
    );
    assert_eq!(last(&at(40)), None);
    let top = at(40);
    let header = (0..top.height())
        .find(|&y| top.row_text(y).contains("FROM THE PAPERS"))
        .unwrap_or(1);
    for scroll in 10..=25 {
        let grid = at(scroll);
        for y in 0..header {
            assert!(!grid.row_text(y).contains(['█', '▒']), "{}", grid.text());
        }
    }
    use cellix_input::Direction;
    for dir in [Direction::Top, Direction::Right, Direction::Right] {
        app.run(Command::Move(dir, false));
    }
    let grid = until(&mut app, "the held step", |t| {
        t.contains("Step 3 · loss 0.7")
    });
    let (x, y) = place(&grid, "TIGER, reproduced", false);
    point_at(&mut app, x + 30, y);
    assert!(screen(&app).text().contains("Step 3 · loss 0.7"));
}

#[cfg(unix)]
fn busy_catch_up() -> (tempfile::TempDir, App) {
    use cellix_agent::AgentState;
    let (_dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    agent_says(&mut app, AgentState::Working, "Working");
    until(&mut app, "offered Stop", |t| t.contains("Stop catching up"));
    (_dir, app)
}

#[cfg(unix)]
fn stop_in_flight(replace: bool) {
    use crate::server::{
        Core,
        state_harness::{StateClient, settle, settle_until},
    };
    use cellix_wire::{
        ClientMsg,
        state::{Act, Action, COMPASS, Outcome},
    };
    let (_dir, app) = busy_catch_up();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (160, 50));
    settle(&mut core, &mut [&mut a]);
    let revision = a.state.replica.compass.as_ref().unwrap().revision;
    let stop = Act {
        epoch: a.state.replica.epoch,
        serial: 99,
        target: COMPASS,
        revision,
        action: Action::Compass(model::Press::CatchUpStop),
    };
    let index = core.app().member_index("catch-up").unwrap();
    let tab = core.app().dock.sessions[index].local_id;
    if replace {
        core.app_mut().dock.sessions[index].local_id = tab + 1;
    } else {
        // The setting, which each poll of Compass reads the number from.
        let app = core.app_mut();
        assert_eq!(app.compass.summaries_a_day, 0);
        app.settings.compass_summaries = Some("3".into());
    }
    settle_until(&mut core, &mut [&mut a], |clients| {
        clients[0].state.replica.compass.as_ref().unwrap().revision != revision
    });
    a.send(&ClientMsg::Act(stop));
    settle(&mut core, &mut [&mut a]);
    if replace {
        assert!(
            a.replies
                .iter()
                .any(|r| r.serial == 99 && r.outcome == Outcome::Conflict)
        );
        assert!(a.state.replica.questions.is_empty());
        core.app_mut().dock.sessions[index].local_id = tab;
    } else {
        assert!(
            a.grid.text().contains("Stop Claude Code?"),
            "{:?}",
            a.replies
        );
    }
    assert_eq!(core.app().member_index("catch-up"), Some(index));
}

#[test]
#[cfg(unix)]
fn state_compass_asks_to_stop_across_an_unrelated_reading() {
    stop_in_flight(false);
}

#[test]
#[cfg(unix)]
fn state_compass_refuses_stop_when_the_offered_tab_was_replaced() {
    stop_in_flight(true);
}

/// A second connection cannot even answer a Stop whose object id it knows.
/// The only agent here is the test project's stand-in.
#[test]
#[cfg(unix)]
fn state_compass_catch_up_stop_belongs_to_one_window_and_one_tab() {
    use crate::server::{
        Core,
        state_harness::{StateClient, settle},
    };
    use cellix_wire::{
        ClientMsg,
        state::{Act, Action, COMPASS, Outcome},
    };
    let (_dir, app) = busy_catch_up();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (160, 50));
    let mut b = StateClient::attach(&mut core, (160, 50));
    settle(&mut core, &mut [&mut a, &mut b]);
    let send = |c: &mut StateClient, serial, target, revision, action| {
        c.send(&ClientMsg::Act(Act {
            epoch: c.state.replica.epoch,
            serial,
            target,
            revision,
            action,
        }));
    };
    a.side_away();
    b.side_away();
    let revision = a.state.replica.compass.as_ref().unwrap().revision;
    send(
        &mut a,
        99,
        COMPASS,
        revision,
        Action::Compass(model::Press::CatchUpTab),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    let index = core.app().member_index("catch-up").unwrap();
    assert!(a.state.window.side.open);
    assert_eq!(
        a.state.window.side.active,
        Some(core.app().dock.sessions[index].object)
    );
    assert!(!b.state.window.side.open);
    let revision = a.state.replica.compass.as_ref().unwrap().revision;
    send(
        &mut a,
        100,
        COMPASS,
        revision,
        Action::Compass(model::Press::CatchUpStop),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Stop Claude Code?"),
        "{:?} {}",
        a.replies,
        a.grid.text()
    );
    assert!(b.state.replica.questions.is_empty() && !b.grid.text().contains("Stop Claude Code?"));
    let id = a.state.replica.questions[0].id;
    let stop = Action::AnswerSeen { index: 1, ms: 1000 };
    send(&mut b, 101, id, 0, stop.clone());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.replies
            .iter()
            .any(|r| r.serial == 101 && r.outcome == Outcome::Rejected)
    );
    assert_eq!(a.state.replica.questions[0].id, id);
    let index = core.app().member_index("catch-up").unwrap();
    // Simulate a replacement reusing the name while the dialog is up.
    let old = core.app().dock.sessions[index].local_id;
    core.app_mut().dock.sessions[index].local_id = old + 1;
    send(&mut a, 102, id, 0, stop);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.replies
            .iter()
            .any(|r| r.serial == 102 && r.outcome == Outcome::Rejected)
    );
    assert!(a.state.replica.questions.is_empty());
    assert_eq!(core.app().member_index("catch-up"), Some(index));
    core.app_mut().dock.sessions[index].local_id = old;
}

#[test]
fn state_compass_adds_the_manuscripts_work_to_the_project_on_the_page() {
    let workspace = project();
    let study = research_project();
    let mut app = App::new(workspace.path().to_path_buf(), (180, 90));
    app.route.set(true);
    let root = app
        .compass
        .track(study.path(), model::Kind::Research)
        .unwrap();
    app.run(Command::ShowCompass);
    app.open_project_compass(root.clone());
    let grid = until(&mut app, "read the other project", |t| {
        t.contains("Project brief") && t.contains("Research")
    });
    click(&mut app, place(&grid, "Research", true));
    let grid = until(&mut app, "showed the manuscript", |t| {
        t.contains("The manuscript") && t.contains("Conclusion")
    });
    let y = place(&grid, "Conclusion", true).1;
    let row = grid.row_text(y);
    let x = row[..row.find("Add a To-do").unwrap()].chars().count() as u16;
    click(&mut app, (x, y));
    assert!(
        cellix_review::todos::list(&root)
            .iter()
            .any(|i| i.text == "Write the Conclusion section"),
        "{}",
        screen(&app).text()
    );
    assert!(cellix_review::todos::list(workspace.path()).is_empty());
}

#[test]
fn state_compass_record_all_stays_for_the_same_notes_only() {
    let dir = project();
    let root = dir.path();
    let run = model::start_catch_up(root, "Claude Code", "catch-up").unwrap();
    let mut ids = Vec::new();
    for title in ["A policy for syncing", "Offline maps before sharing"] {
        ids.push(
            model::note(
                root,
                NoteKind::Change,
                NewNote {
                    title: title.into(),
                    why: "It came up in review".into(),
                    by: "Claude Code".into(),
                    catch_up: Some(run.clone()),
                    ..Default::default()
                },
            )
            .unwrap(),
        );
    }
    model::end_catch_up(root, &run, model::CatchUpEnd::Finished, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (170, 50));
    app.route.set(true);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "the notes", |t| t.contains("2 notes wait for"));
    click(&mut app, place(&grid, "Review them", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Record all 2", false));
    assert!(screen(&app).text().contains("Yes, record all"));
    app.compass.projects[0].where_it_stands = "A refreshed release summary.".into();
    let grid = until(&mut app, "an unrelated reading", |t| {
        t.contains("A refreshed release summary")
    });
    assert!(grid.text().contains("Yes, record all"));
    model::edit(root, &ids[0], "Change the sync policy", "").unwrap();
    app.compass.read();
    let grid = until(&mut app, "the edited note", |t| {
        t.contains("Change the sync policy")
    });
    assert!(!grid.text().contains("Yes, record all"));
    assert!(model::notes(root).iter().all(|n| !n.confirmed));
}

/// The frame's dock.active belongs to the frame. In state the starting
/// window should see the agent and a second window should keep its tab.
#[test]
#[cfg(unix)]
fn state_compass_catch_up_delivers_the_prompt_and_counts_notes_in_the_starting_window() {
    use crate::server::{
        Core,
        state_harness::{StateClient, settle, settle_until},
    };
    use cellix_agent::AgentState;
    use cellix_wire::{Input, Mods, MouseKind};
    let (dir, mut app) = catch_up_project((160, 50));
    app.start_stand_in("Codex", "exec sleep 60");
    let other = app.dock.sessions[0].object;
    let mut core = Core::new(app, None);
    core.app_mut()
        .state_compass_press(model::Press::Track { research: false })
        .unwrap();
    let mut a = StateClient::attach(&mut core, (160, 50));
    let mut b = StateClient::attach(&mut core, (160, 50));
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients[0]
            .state
            .replica
            .compass
            .as_ref()
            .is_some_and(|c| !c.shown.projects.is_empty())
    });
    b.state.window.side.active = Some(other);
    b.state.window.side.bring();
    let watch = b.state.window.watch(&mut b.state.replica);
    b.out(watch);
    // A terminal opens the sidebar. An unframed Desktop pane opens All projects.
    a.state.window.foot.framed = true;
    let show = a
        .state
        .window
        .command(
            &mut a.state.replica,
            Command::ShowCompass,
            &cellix_render::CellMeasure,
        )
        .unwrap();
    a.out(show);
    a.side_away();
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(b.state.window.side.active, Some(other));
    a.input(Input::Mouse {
        kind: MouseKind::Move,
        steps: 1,
        x: 0.5,
        y: 0.5,
        mods: Mods::default(),
    });
    let (x, y) = on_row(&a.grid, "Not now", "Start");
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    agent_shows(core.app_mut(), "noted two");
    let started: Vec<_> = model::load(dir.path())
        .into_iter()
        .filter(|l| l.kind == "catch_up")
        .collect();
    assert_eq!(started.len(), 1);
    let id = &started[0].id;
    let text = agent_screen(core.app());
    assert!(
        text.contains(&format!("stand-in up as Claude Code for {id}")),
        "{text}"
    );
    assert!(!text.contains("argv:") && !text.contains("got:"), "{text}");
    let index = core.app().member_index("catch-up").unwrap();
    let agent = core.app().dock.sessions[index].object;
    core.app_mut().compass.read();
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients[0].state.replica.compass.as_ref().is_some_and(|c| {
            c.shown.projects[0]
                .catch_ups
                .runs
                .iter()
                .any(|r| &r.id == id && r.left == 2)
        })
    });
    assert!(
        a.grid.text().contains("2 notes so far."),
        "{}",
        a.grid.text()
    );
    assert!(a.state.window.side.open);
    assert_eq!(a.state.window.side.active, Some(agent));
    assert!(b.state.window.side.open);
    assert_eq!(b.state.window.side.active, Some(other));
    let notes = model::notes(dir.path());
    assert_eq!(notes.len(), 2);
    assert!(
        notes
            .iter()
            .all(|n| n.catch_up.as_ref() == Some(id) && !n.confirmed)
    );

    agent_says(core.app_mut(), AgentState::Working, "Working");
    settle(&mut core, &mut [&mut a, &mut b]);
    agent_says(core.app_mut(), AgentState::Idle, "Finished");
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients[0]
            .state
            .replica
            .compass
            .as_ref()
            .is_some_and(|c| c.shown.running.is_none())
    });
    assert!(
        model::load(dir.path())
            .iter()
            .any(|l| l.kind == "catch_up_end" && &l.id == id && l.title == "finished")
    );
    assert_eq!(b.state.window.side.active, Some(other));
}

/// The running card may reach the window before a broker's tab does.
#[test]
#[cfg(unix)]
fn state_compass_go_says_why_when_the_tab_has_not_joined() {
    use crate::server::{
        Core,
        state_harness::{StateClient, settle},
    };
    use cellix_wire::{
        ClientMsg,
        state::{Act, Action, COMPASS, Outcome},
    };
    let (_dir, mut app) = busy_catch_up();
    let index = app.member_index("catch-up").unwrap();
    let held = app.dock.sessions.remove(index);
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (160, 50));
    settle(&mut core, &mut [&mut a]);
    let card = a.state.replica.compass.as_ref().unwrap();
    assert!(card.shown.running.is_some());
    a.send(&ClientMsg::Act(Act {
        epoch: a.state.replica.epoch,
        serial: 99,
        target: COMPASS,
        revision: card.revision,
        action: Action::Compass(model::Press::CatchUpTab),
    }));
    settle(&mut core, &mut [&mut a]);
    core.app_mut().dock.sessions.insert(index, held);
    assert!(
        a.replies.iter().any(|r| r.serial == 99
            && r.outcome == Outcome::Rejected
            && r.correction
                .as_deref()
                .is_some_and(|s| s.contains("hasn't joined"))),
        "{:?}",
        a.replies
    );
}
