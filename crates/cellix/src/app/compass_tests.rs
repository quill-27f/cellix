//! Compass in the window, driven as a person would: tracked from the sidebar, its item in the
//! bar at the foot, All projects, a project's map and its marks, an agent's note answered,
//! and the plan then and now. Each on a repository the test builds, read off the drawn grid.

use std::fs;
use std::path::Path;
use std::process::Command as Git;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use cellix_review::compass::{self as model, NewNote, NoteKind};
use tempfile::TempDir;

use super::{App, SidebarView};
use crate::above::Tab;
use crate::workspaces::{Starter, Workspace, Workspaces};

const DAY_SECS: u64 = 86_400;

fn now_secs() -> u64 {
    crate::compass::now_ms() / 1000
}

fn git(root: &Path, args: &[&str], at: u64) {
    let date = format!("@{at} +0000");
    let out = Git::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn commit(root: &Path, file: &str, text: &str, subject: &str, days_ago: u64) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    let at = now_secs() - days_ago * DAY_SECS;
    git(root, &["add", "-A"], at);
    git(root, &["commit", "-q", "-m", subject], at);
}

/// A product: a plan that changed, a decision made, a release, and a commit yesterday.
fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let start = now_secs() - 21 * DAY_SECS;
    git(root, &["init", "-q", "-b", "main"], start);
    git(root, &["config", "user.email", "t@example.com"], start);
    git(root, &["config", "user.name", "T"], start);
    commit(
        root,
        "docs/PLAN.md",
        "# Plan\n\n## Scope\n\n## Store\n",
        "Plan the work",
        20,
    );
    commit(
        root,
        "docs/DECISIONS.md",
        "# Decisions\n\n### D1 Use SQLite [resolved]\n\nOne file is enough for one person.\n",
        "Decide the store",
        15,
    );
    commit(
        root,
        "CHANGELOG.md",
        "# Changelog\n\n## [0.1.0] - 2026-01-01\n\nThe first useful release.\n",
        "Release 0.1.0",
        10,
    );
    commit(
        root,
        "docs/PLAN.md",
        "# Plan\n\n## Scope\n\n## Sync over HTTP\n\n### Offline first\n",
        "Change the plan",
        5,
    );
    commit(root, "src.txt", "x\n", "Fix the sync retry loop", 1);
    dir
}

/// An agent's note waiting for the person: a change of plan, with its reason.
fn agent_note(root: &Path, title: &str) -> String {
    model::note(
        root,
        NoteKind::Change,
        NewNote {
            title: title.into(),
            why: "SSH keys are a hurdle for most people".into(),
            by: "claude".into(),
            ..NewNote::default()
        },
    )
    .unwrap()
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// Polls the app until what's drawn satisfies `done`, as the loop would while Compass's
/// thread reads; fails with the screen after a while.
fn until(app: &mut App, what: &str, done: impl Fn(&str) -> bool) -> Grid {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let grid = screen(app);
        if done(&grid.text()) {
            return grid;
        }
        assert!(Instant::now() < deadline, "never {what}:\n{}", grid.text());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Where `words` start on screen: their column and row, the last row that has them when
/// `last`, else the first.
/// A run's list row, told from the status line and the legend by its state: the row
/// whose words say `words` and the run's state.
fn list_row(grid: &Grid, words: &str) -> (u16, u16) {
    let y = (0..grid.height())
        .find(|y| {
            let row = grid.row_text(*y);
            row.contains(words)
                && (row.contains("Done") || row.contains("Unpin") || row.contains("Running"))
        })
        .unwrap_or_else(|| panic!("{words:?}'s list row isn't drawn:\n{}", grid.text()));
    let row = grid.row_text(y);
    let at = row.find(words).unwrap();
    ((row[..at].chars().count()) as u16, y)
}

fn place(grid: &Grid, words: &str, last: bool) -> (u16, u16) {
    let mut rows = (0..grid.height()).filter(|y| grid.row_text(*y).contains(words));
    let y = if last { rows.next_back() } else { rows.next() };
    let y = y.unwrap_or_else(|| panic!("{words:?} isn't drawn:\n{}", grid.text()));
    let text = grid.row_text(y);
    let at = text.find(words).unwrap();
    (text[..at].chars().count() as u16, y)
}

fn click(app: &mut App, (x, y): (u16, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// Moves the pointer to (x, y), as the mouse does, which puts a row's hover controls up.
fn point_at(app: &mut App, x: u16, y: u16) {
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

/// Where `words` start on the row that also has `row`: a card's button beside another.
fn on_row(grid: &Grid, row: &str, words: &str) -> (u16, u16) {
    let (_, y) = place(grid, row, false);
    let text = grid.row_text(y);
    let at = text
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} isn't on the row of {row:?}: {text}"));
    (text[..at].chars().count() as u16, y)
}

fn foot(grid: &Grid) -> String {
    grid.row_text(grid.height() - 1)
}

/// The window around a workspace on `root`, with the bar at its foot and the layer above it
/// when that's asked for.
fn window(root: &Path, size: (u16, u16)) -> Workspaces {
    let start: Starter = Box::new(|root, size| Workspace {
        space: App::new(root, size).into(),
        server: None,
    });
    let mut spaces = Workspaces::new(size, "dev-box".to_string(), start);
    spaces.open(root.to_path_buf());
    spaces
}

fn window_screen(spaces: &Workspaces) -> Grid {
    let (width, height) = spaces.size();
    let mut grid = Grid::new(width, height, spaces.app().background());
    spaces.draw(&mut grid);
    spaces.written();
    grid
}

/// Polls the window until what's drawn satisfies `done`.
fn window_until(spaces: &mut Workspaces, what: &str, done: impl Fn(&str) -> bool) -> Grid {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        spaces.poll();
        let grid = window_screen(spaces);
        if done(&grid.text()) {
            return grid;
        }
        assert!(Instant::now() < deadline, "never {what}:\n{}", grid.text());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn press(spaces: &mut Workspaces, (x, y): (u16, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        spaces.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// A tracked project with an agent's note waiting, in a window, read: All projects has it.
fn tracked_window(size: (u16, u16)) -> (TempDir, Workspaces) {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut spaces = window(dir.path(), size);
    spaces.app_mut().run(Command::CompassTrack);
    window_until(&mut spaces, "read the project", |t| {
        t.contains("1 needs you")
    });
    (dir, spaces)
}

/// The state window owns its sidebar. Track and untrack from what
/// it paints, leaving the server's view free to show another panel.
#[test]
fn the_state_compass_sidebar_tracks_the_project_and_keeps_the_file_beside_it() {
    let dir = project();
    let mut app = App::new(dir.path().to_path_buf(), (160, 44));
    app.route.set(true);
    app.open(&dir.path().join("docs/PLAN.md")).unwrap();
    app.run(Command::ShowCompass);
    let grid = screen(&app);
    let text = grid.text();
    for word in [
        "COMPASS",
        "It's research",
        "Track this workspace",
        "Sync over HTTP",
    ] {
        assert!(text.contains(word), "{word} in {text}");
    }
    assert!(!text.contains("## "), "the plan is its page: {text}");
    assert!(!foot(&grid).contains("Compass"));
    click(&mut app, place(&grid, "Track this workspace", false));
    let grid = until(&mut app, "tracked this project", |t| {
        t.contains("THIS PROJECT")
    });
    for word in [
        "Moving",
        "Fix the sync retry loop.",
        "Map",
        "Plan then and now",
        "RECENT",
        "Use SQLite.",
    ] {
        assert!(grid.text().contains(word), "{word} in {}", grid.text());
    }
    assert!(foot(&grid).contains("Compass"));
    assert!(!grid.text().contains("All projects"));
    app.run(Command::CompassUntrack);
    let grid = screen(&app);
    assert!(
        grid.text().contains("Track this workspace") && !foot(&grid).contains("Compass"),
        "{}",
        grid.text()
    );
    app.run(Command::ShowCompass);
    assert!(!screen(&app).text().contains("Track this workspace"));
}

/// Not tracked, the sidebar's view says what Compass is and offers to track the workspace;
/// a press tracks it, and once it's read the view shows the project, its status, where it
/// stands and its parts, and the bar at the foot has Compass's item. Stopping tracking from
/// the palette's command takes the item away again.
#[test]
fn a_workspace_is_tracked_from_the_sidebar() {
    let dir = project();
    let mut app = App::new(dir.path().to_path_buf(), (160, 44));
    app.run(Command::ShowCompass);
    assert!(app.view.sidebar_view == SidebarView::Compass);
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "COMPASS",
        "Compass keeps where",
        "Track this workspace",
        "It's research",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(
        !foot(&grid).contains("Compass"),
        "nothing tracked, no item: {}",
        foot(&grid)
    );

    click(&mut app, place(&grid, "Track this workspace", false));
    let grid = until(&mut app, "showed the project", |t| {
        t.contains("THIS PROJECT")
    });
    let text = grid.text();
    let name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    for words in [
        name.as_str(),
        "Moving",
        "Fix the sync retry loop.",
        "Map",
        "Plan then and now",
        "RECENT",
        "Use SQLite.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // All projects is above the workspaces, not a row of this one's.
    assert!(!text.contains("All projects"), "{text}");
    assert!(foot(&grid).contains("Compass"), "the item: {}", foot(&grid));
    assert!(
        !foot(&grid).contains("needs you"),
        "nothing needs you: {}",
        foot(&grid)
    );

    app.run(Command::CompassUntrack);
    let grid = screen(&app);
    assert!(
        app.status_compass().is_none() && !foot(&grid).contains("◈"),
        "untracked: {}",
        foot(&grid)
    );
    assert!(
        grid.text().contains("Track this workspace"),
        "{}",
        grid.text()
    );
}

/// The bar's item counts what needs the person, in their colour's words, and a press opens
/// the layer above the workspaces on All projects: what changed since they last looked, and a
/// row for the project with its status, where it stands and what needs it, with the layer's
/// tabs along its top. A second press puts the layer away. Narrow, the item is its mark and
/// the count.
#[test]
fn the_bar_item_counts_what_needs_you_and_opens_all_projects() {
    let (dir, mut spaces) = tracked_window((160, 44));
    let grid = window_screen(&spaces);
    // The status bar's row: with the bar's items it has, the workspaces have a row of their
    // own under it.
    let status = |spaces: &Workspaces, grid: &Grid| grid.row_text(spaces.app().size().1 - 1);
    let row = status(&spaces, &grid);
    assert!(
        row.contains("Compass") && row.contains("1 needs you"),
        "{row}"
    );
    let (bell, _) = spaces.app().status_bell().unwrap();
    let (_, end) = spaces.app().status_compass().unwrap();
    assert!(end < bell, "before the bell: {end} {bell}");

    press(&mut spaces, place(&grid, "1 needs you", true));
    assert_eq!(spaces.layer.as_ref().map(|l| l.tab), Some(Tab::Projects));
    assert!(
        spaces.app().compass_page.is_none(),
        "not a tab in the workspace"
    );
    let grid = window_screen(&spaces);
    let text = grid.text();
    let name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    for words in [
        "All projects",
        "1 project tracked",
        "Manage",
        "SINCE YOU LAST LOOKED",
        "WHERE EACH ONE IS",
        "Today",
        "claude noted, for your yes",
        "Fix the sync retry loop.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // The layer's tabs along its top, and the way back.
    let top = grid.row_text(0);
    for words in [
        "Workspaces",
        "All projects",
        "Notifications",
        &format!("Back to {name}"),
    ] {
        assert!(top.contains(words), "{words:?} missing: {top}");
    }
    // Pressed again, the layer goes, and the workspace is as it was.
    let grid = window_screen(&spaces);
    press(&mut spaces, place(&grid, "1 needs you", true));
    assert!(spaces.layer.is_none());
    assert!(!window_screen(&spaces).row_text(0).contains("Notifications"));

    // Narrow, the item keeps its mark and the count.
    spaces.handle(Event::Resize(80, 30));
    let grid = window_screen(&spaces);
    let row = status(&spaces, &grid);
    assert!(row.contains('1') && !row.contains("needs you"), "{row}");
    assert!(spaces.app().status_compass().is_some());
}

/// The bell, the Notifications tab and the bar count one set of what needs the person: what
/// the agents ask and what Compass has in every tracked project. Notifications lists Compass's
/// under NEEDS YOU, by its project, with "Open in Compass" and no ×, since it goes when it's
/// answered there; a press opens the project's page. The bar's two items each say whose they
/// are. The bar said "3 need you" beside a bell with no count while Notifications said it
/// showed "what needs you first" (the release review of 0.36.0).
#[test]
fn the_bell_and_notifications_count_what_compass_has_for_you() {
    use cellix_agent::{AgentEvent, AgentState, Request};
    let (dir, mut spaces) = tracked_window((160, 44));
    let status = |spaces: &Workspaces, grid: &Grid| grid.row_text(spaces.app().size().1 - 1);
    // The digits the bell says, read off the bar where it's drawn.
    let bell = |spaces: &Workspaces, grid: &Grid| -> String {
        let (at, end) = spaces.app().status_bell().expect("a bell");
        let row: Vec<char> = status(spaces, grid).chars().collect();
        row[usize::from(at)..usize::from(end).min(row.len())]
            .iter()
            .filter(|c| c.is_ascii_digit())
            .collect()
    };
    let grid = window_screen(&spaces);
    assert!(status(&spaces, &grid).contains("1 needs you"));
    assert_eq!(bell(&spaces, &grid), "1", "{}", status(&spaces, &grid));
    let listed = spaces.app().inbox_listed();
    assert_eq!(crate::inbox::count(&listed), 1, "{listed:?}");
    assert!(
        listed[0].item.kind == crate::inbox::Kind::Compass,
        "{listed:?}"
    );

    // Notifications lists it, by its project, under NEEDS YOU, and its tab says the bell's 1.
    let (at, _) = spaces.app().status_bell().unwrap();
    let foot_row = spaces.app().size().1 - 1;
    press(&mut spaces, (at, foot_row));
    assert_eq!(
        spaces.layer.as_ref().map(|l| l.tab),
        Some(Tab::Notifications)
    );
    let grid = window_screen(&spaces);
    let text = grid.text();
    let name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    for words in [
        "Needs you 1",
        "NEEDS YOU",
        name.as_str(),
        "claude noted, for your yes",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Under the pointer, what a press does, and no × to let it go.
    let (x, y) = place(&grid, "claude noted, for your yes", false);
    spaces.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
    let grid = window_screen(&spaces);
    let row = grid.row_text(y);
    assert!(row.contains("Open in Compass"), "{row}");
    assert!(!row.contains('×'), "{row}");
    // A press opens the project's page, in its workspace.
    press(&mut spaces, (x, y));
    assert!(spaces.layer.is_none());
    let page = spaces.app().compass_page.as_ref();
    assert!(
        page.is_some_and(|p| p.project.is_some()),
        "the project's page"
    );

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
    let row = status(&spaces, &grid);
    assert!(row.contains("An agent needs you (1)"), "{row}");
    assert!(row.contains("1 needs you"), "{row}");
    assert_eq!(bell(&spaces, &grid), "2", "{row}");
    assert_eq!(crate::inbox::count(&spaces.app().inbox_listed()), 2);
}

/// A press on a project's row opens its page: its header, the view switch and the map, with
/// the newest thing that waits on the person in detail. A press on another mark shows that
/// one, in three layers, and its evidence once asked for.
#[test]
fn a_project_row_opens_its_map_and_a_mark_shows_its_detail() {
    let (_dir, mut spaces) = tracked_window((170, 50));
    spaces.app_mut().run(Command::CompassAllProjects);
    spaces.poll();
    let grid = window_screen(&spaces);
    // The press closes the layer and opens the project's Compass in its workspace: the
    // sidebar's view, and its map in front.
    press(&mut spaces, place(&grid, "Fix the sync retry loop.", true));
    assert!(spaces.layer.is_none(), "the layer went");
    let mut app = spaces.list.remove(0).space;
    assert!(app.view.sidebar_view == SidebarView::Compass);
    let grid = until(&mut app, "opened the project", |t| {
        t.contains("← All projects")
    });
    assert!(grid.text().contains("Project brief"), "{}", grid.text());
    click(&mut app, place(&grid, "Map", true));
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Map",
        "Decisions",
        "Plan then and now",
        "Press a mark to read it.",
        "Releases",
        "Side paths",
        // The note is what waits, so it's what's shown.
        "Change of plan",
        "Plan changed: sync goes over HTTP.",
        "SSH keys are a hurdle for most people.",
        "you haven't said yes",
        "More detail: where this comes from",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }

    // The decision's mark, on the Decisions lane.
    let lane = (0..grid.height())
        .find(|y| {
            let row = grid.row_text(*y);
            row.contains("Decisions ") && row.contains("─") && row.contains('●')
        })
        .unwrap_or_else(|| panic!("no decision mark:\n{text}"));
    let row = grid.row_text(lane);
    let x = row[..row.find('●').unwrap()].chars().count() as u16;
    click(&mut app, (x, lane));
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("Decided: Use SQLite."), "{text}");
    assert!(
        text.contains("One file is enough for one person."),
        "{text}"
    );
    assert!(!text.contains("you haven't said yes"), "{text}");

    click(&mut app, place(&grid, "More detail", false));
    let text = screen(&app).text();
    assert!(text.contains("Decision file"), "{text}");
    assert!(text.contains("docs/DECISIONS.md D1"), "{text}");
}

/// An agent's note is a card in the sidebar; Yes records it in the project's log, and it
/// leaves what needs the person, in the view and in the bar's count. Not a decision sets
/// another aside.
#[test]
fn an_agents_note_confirmed_from_the_sidebar_leaves_what_needs_you() {
    let dir = project();
    let first = agent_note(dir.path(), "Sync goes over HTTP");
    let mut app = App::new(dir.path().to_path_buf(), (160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "showed the note", |t| {
        t.contains("Yes, record it")
    });
    let text = grid.text();
    for words in [
        "NEEDS YOU",
        "A change of plan",
        "Sync goes over HTTP.",
        "Written by claude",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(foot(&grid).contains("1 needs you"), "{}", foot(&grid));

    click(&mut app, place(&grid, "Yes, record it", false));
    let grid = screen(&app);
    assert!(!grid.text().contains("NEEDS YOU"), "{}", grid.text());
    assert!(!foot(&grid).contains("needs you"), "{}", foot(&grid));
    let notes = model::notes(dir.path());
    assert!(
        notes.iter().any(|n| n.id == first && n.confirmed),
        "{notes:?}"
    );
    // The next read from the log says the same.
    app.compass.read();
    let grid = until(&mut app, "read the answer", |t| t.contains("THIS PROJECT"));
    assert!(!grid.text().contains("NEEDS YOU"), "{}", grid.text());

    let second = agent_note(dir.path(), "Drop the CRDT approach");
    app.compass.read();
    let grid = until(&mut app, "showed the second", |t| {
        t.contains("Not a decision")
    });
    click(&mut app, place(&grid, "Not a decision", false));
    assert!(!screen(&app).text().contains("NEEDS YOU"));
    assert!(model::notes(dir.path()).iter().all(|n| n.id != second));
}

/// Every count of what needs the person agrees (to-do 65): the sidebar's NEEDS YOU says what
/// the bar's item says, across every tracked project, and what waits in another project is a
/// row of its own, which opens All projects. A note whose event wasn't read has nothing to
/// show, and counts nowhere. The sidebar said 2 and listed one row while the bar said 3.
///
/// What the heading counts is all that sits under it before the next heading: this project's
/// card, then the other projects' row, with the offer to catch up under This project. The
/// Brief says how many are this project's of the count the bar says. Beside a heading's 3 the
/// sidebar showed a row, "Other projects · 1", and the card after it as if under no heading,
/// and the Brief said "2 things need you" beside the bar's "3 need you" (the release review of
/// 0.36.0).
#[test]
fn compass_counts_what_needs_you_as_the_bar_does() {
    check_compass_counts_what_needs_you_as_the_bar_does(false);
}

#[test]
fn state_compass_counts_what_needs_you_as_the_bar_does() {
    check_compass_counts_what_needs_you_as_the_bar_does(true);
}

fn check_compass_counts_what_needs_you_as_the_bar_does(state_window: bool) {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut app = App::new(dir.path().to_path_buf(), (160, 50));
    if state_window {
        app.route.set(true);
    }
    app.run(Command::CompassTrack);
    until(&mut app, "showed the note", |t| {
        t.contains("Yes, record it")
    });
    // Another tracked project, read with a note waiting, and a note it can't show.
    let mut other = app.compass.projects[0].clone();
    other.root = dir.path().join("elsewhere");
    other.name = "elsewhere".into();
    let mut lost = other.needs_you[0].clone();
    lost.id = "never-read".into();
    other.needs_you.push(lost);
    app.compass.projects.push(other);
    // And the offer to catch up on this project's history, which isn't one of them.
    let catch_ups = &mut app.compass.projects[0].catch_ups;
    catch_ups.runs.clear();
    catch_ups.later = None;
    catch_ups.worth = true;
    // Give the link its next reading without polling the synthetic second
    // project away.
    if state_window {
        // The frame below sets its page's previous look to zero. A state
        // window takes that value from the reading when it opens the page.
        app.compass.tracking.look(&app.compass.projects[0].root, 0);
        let until = Instant::now() + Duration::from_secs(3);
        while !foot(&screen(&app)).contains("2 need you") && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let grid = screen(&app);
    assert!(foot(&grid).contains("2 need you"), "{}", foot(&grid));
    let (_, heading_at) = place(&grid, "NEEDS YOU", false);
    let heading = grid.row_text(heading_at);
    assert!(heading.trim_end().ends_with('2'), "{heading}");
    // This project's note, and the other's as a row, both before the next heading; the offer
    // after it.
    let text = grid.text();
    let (_, card_at) = place(&grid, "Sync goes over HTTP.", false);
    let (x, others_at) = place(&grid, "Other projects", false);
    let (_, next_at) = place(&grid, "THIS PROJECT", false);
    let (_, offer_at) = place(&grid, "Catch up on this", false);
    assert!(
        heading_at < card_at && card_at < others_at && others_at < next_at,
        "{text}"
    );
    assert!(
        next_at < offer_at,
        "the offer is this project's:
{text}"
    );
    assert!(
        grid.row_text(others_at).contains("1 needs you"),
        "{}",
        grid.row_text(others_at)
    );
    click(&mut app, (x, others_at));
    assert!(
        matches!(
            app.workspace_request,
            Some(super::WorkspaceRequest::Above(Tab::Projects))
        ),
        "opens All projects"
    );
    app.workspace_request = None;

    // The Brief, with no sidebar beside it, says how many are here of the count the bar says;
    // beside the sidebar it leaves them to the sidebar.
    let root = app.compass.projects[0].root.clone();
    app.open_project_compass(root.clone());
    if let Some(page) = &mut app.compass_page {
        page.seen_before.insert(root, Some(0));
    }
    if state_window {
        app.run(Command::ToggleSidebar);
    } else {
        app.view.show_sidebar = false;
    }
    // Drawn as it is: a poll could read the projects again, without the one made up here.
    let grid = screen(&app);
    // The paragraph's lines as one, without the marks the grid's text has at rows' starts.
    let private = |c: char| ('\u{E000}'..='\u{F8FF}').contains(&c) || u32::from(c) >= 0xF_0000;
    let text = grid.text();
    let words = text.split_whitespace().filter(|w| !w.chars().any(private));
    let flat = words.collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains(
            "1 thing here needs you, of 2 across tracked projects. Claude noted, for your yes"
        ),
        "{flat}"
    );
    assert!(foot(&grid).contains("2 need you"), "{}", foot(&grid));
    if state_window {
        app.run(Command::ToggleSidebar);
    } else {
        app.view.show_sidebar = true;
    }
    let text = screen(&app).text();
    assert!(text.contains("Since you last looked"), "{text}");
    assert!(!text.contains("here needs you"), "{text}");
}

#[test]
fn compass_plan_refreshes_when_a_saved_harness_appears_or_changes() {
    let dir = project();
    let mut app = App::new(dir.path().to_path_buf(), (110, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "tracked project's links", |t| {
        t.contains("THIS PROJECT")
    });
    click(&mut app, place(&grid, "Plan then and now", false));
    let grid = until(&mut app, "compared the plan", |t| t.contains("ADDED"));
    assert!(!grid.text().contains("Harness proposal"));

    let proposal = crate::harness::preview(
        "Ship the offline map",
        &["engineering"],
        &["Routes open in airplane mode."],
        None,
    )
    .unwrap();
    crate::harness::save(dir.path(), &proposal).unwrap();
    let grid = until(&mut app, "observed the new proposal", |t| {
        t.contains("Ship the offline map")
    });
    for words in [
        "Harness proposal",
        "Acceptance criteria",
        "Routes open in airplane mode.",
        "Required gates",
        "Exercise the changed behavior",
        crate::harness::FILE_NAME,
    ] {
        assert!(
            grid.text().contains(words),
            "{words} missing: {}",
            grid.text()
        );
    }

    let path = dir.path().join(crate::harness::FILE_NAME);
    fs::write(&path, "invalid").unwrap();
    let grid = until(&mut app, "reported the invalid proposal", |t| {
        t.contains("could not read a valid harness")
    });
    assert!(!grid.text().contains("Ship the offline map"));
}

/// The plan then and now: the plan as first committed against the file now, its headings
/// added, gone and kept, the line that sums it up, and the changes between with reasons.
#[test]
fn the_plan_then_and_now_lists_headings_kept_added_and_gone() {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut app = App::new(dir.path().to_path_buf(), (170, 60));
    app.run(Command::CompassTrack);
    until(&mut app, "read the project", |t| t.contains("1 needs you"));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Plan then and now", false));
    let grid = until(&mut app, "compared the plan", |t| t.contains("ADDED"));
    let text = grid.text();
    for words in [
        "1 kept, 2 added, 1 gone; 1 change not confirmed.",
        "docs/PLAN.md, as it was on",
        "The start",
        "ADDED",
        "Sync over HTTP",
        "Offline first",
        "GONE",
        "Store",
        "KEPT",
        "Scope",
        "CHANGES IN BETWEEN",
        "Plan changed: sync goes over HTTP.",
        "SSH keys are a hurdle for most people.",
        "Not confirmed by you",
        "Decided: Use SQLite.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
}

/// A research project: a question for a plan, published rows, three runs (two done, one
/// running at 40% with a better number that isn't final), a paper of five sections in every
/// state with one in a file of its own, a figure, and an agent's note that one section is
/// behind the work.
fn research_project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let start = now_secs() - 12 * DAY_SECS;
    git(root, &["init", "-q", "-b", "main"], start);
    git(root, &["config", "user.email", "t@example.com"], start);
    git(root, &["config", "user.name", "T"], start);
    let write = |file: &str, text: &str| {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/reference.json",
        r#"[{"name": "SASRec", "source": "Kang and McAuley 2018", "metrics": {"Recall@10": 0.0605, "NDCG@10": 0.0318}},
            {"name": "TIGER", "source": "Rajput et al. 2023", "metrics": {"Recall@10": 0.0648, "NDCG@10": 0.0384}}]"#,
    );
    write(
        "runs/a-tiger/results.json",
        r#"{"method": "TIGER, reproduced", "status": "done", "metrics": {"Recall@10": 0.0701, "NDCG@10": 0.0350, "loss": 1.25}, "note": "three numbers per ID"}"#,
    );
    write(
        "runs/b-text/results.json",
        r#"{"method": "Item text IDs", "status": "done", "metrics": {"Recall@10": 0.0612, "NDCG@10": 0.0401, "loss": 1.5}}"#,
    );
    write(
        "runs/c-big/results.json",
        r#"{"method": "Bigger IDs", "status": "running", "progress": 0.4, "metrics": {"Recall@10": 0.09, "loss": 0.9}}"#,
    );
    let words = |n: usize| "word ".repeat(n);
    write(
        "paper/main.tex",
        &format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\section{{Introduction}}\n{}\n\\section{{Related work}}\n{}\n\\input{{method}}\n\\section{{Results}}\n\\begin{{figure}}\n\\includegraphics[width=\\linewidth]{{figs/arch}}\n\\caption{{The model as built}}\n\\end{{figure}}\n\\section{{Conclusion}}\n\\end{{document}}\n",
            words(200),
            words(170)
        ),
    );
    write(
        "paper/method.tex",
        "\\section{Method}\nIDs have three numbers. % TODO\n",
    );
    write("paper/figs/arch.png", "a picture");
    write("docs/PLAN.md", "# Plan\n\n## Question\n");
    write(".gitignore", ".cellix/\n");
    commit(root, "notes.txt", "n\n", "Start the study", 2);
    model::note(
        root,
        NoteKind::Paper,
        NewNote {
            title: "Related work still cites last year's numbers".into(),
            by: "claude".into(),
            ..NewNote::default()
        },
    )
    .unwrap();
    dir
}

/// Tracks the workspace as research from the sidebar: the box, then the button.
fn track_research(app: &mut App) -> Grid {
    app.run(Command::ShowCompass);
    let grid = screen(app);
    click(app, place(&grid, "It's research", false));
    let grid = screen(app);
    click(app, place(&grid, "Track this workspace", false));
    until(app, "read the research project", |t| {
        t.contains("THIS PROJECT")
    })
}

/// Opens the Research view from the sidebar's link to it.
fn open_research(app: &mut App) -> Grid {
    let grid = screen(app);
    click(app, place(&grid, "runs done", true));
    screen(app)
}

#[test]
fn the_state_research_page_scrolls_over_the_table_and_products_have_no_research_tab() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    app.route.set(true);
    assert!(track_research(&mut app).text().contains("2 of 3 runs done"));
    let grid = open_research(&mut app);
    for label in ["Map", "Decisions", "Plan then and now", "Table 1 · Results"] {
        assert!(grid.text().contains(label), "{}", grid.text());
    }
    app.handle(Event::Resize(170, 30));
    let grid = screen(&app);
    let (x, y) = place(&grid, "Table 1", false);
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::ScrollDown,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
    let next = screen(&app);
    assert!(place(&next, "Table 1", false).1 < y, "{}", next.text());

    let product = project();
    let mut app = App::new(product.path().to_path_buf(), (170, 70));
    app.route.set(true);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the product", |t| t.contains("THIS PROJECT"));
    assert!(!grid.text().contains(" runs"));
    click(&mut app, place(&grid, "Map", false));
    let text = screen(&app).text();
    assert!(
        text.contains("Plan then and now") && !text.contains("Research"),
        "{text}"
    );
}

/// Only a research project has the Research view, as a tab on its page and a row under
/// This project; a product has neither.
#[test]
fn only_a_research_project_has_a_research_view() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    let grid = track_research(&mut app);
    assert!(grid.text().contains("2 of 3 runs done"), "{}", grid.text());
    let grid = open_research(&mut app);
    let text = grid.text();
    for words in ["Map", "Decisions", "Plan then and now", "Table 1 · Results"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }

    // In a window too short for all of it, the wheel over the page scrolls it.
    app.handle(Event::Resize(170, 30));
    let grid = screen(&app);
    let (x, y) = place(&grid, "Table 1", false);
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::ScrollDown,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
    let top = app.compass_page.as_ref().map_or(0, |page| page.top);
    assert!(top > 0, "scrolled: {top}");

    let product = project();
    let mut app = App::new(product.path().to_path_buf(), (170, 70));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the product", |t| t.contains("THIS PROJECT"));
    assert!(!grid.text().contains(" runs"), "{}", grid.text());
    click(&mut app, place(&grid, "Map", false));
    let text = screen(&app).text();
    assert!(text.contains("Plan then and now"), "{text}");
    assert!(!text.contains("Research"), "{text}");
}

/// The Runs view charts a run's history step by step, as W&B's workspace does: a run picked
/// from the rows, its metric from the chips, the exact sample under the pointer or the keys
/// said under the chart, a second run pinned on the same axes, and a run with no history
/// saying so.
#[test]
#[cfg(unix)]
fn the_runs_view_charts_a_run_step_by_step_and_pins_a_second() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    // A falling loss, step 3 said twice with the later line winning; and a shorter one.
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 0.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 0.7}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 0.65}}\n",
            "{\"step\": 4, \"metrics\": {\"loss\": 0.6}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    write(
        "runs/c-big/history.jsonl",
        "{\"step\": 10, \"metrics\": {\"loss\": 0.9}}\n",
    );
    write(
        "runs/d-plain/results.json",
        r#"{"method": "Plain vanilla", "status": "done", "metrics": {"Recall@10": 0.0502, "loss": 2.2}}"#,
    );
    write(
        "runs/b-text/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 2.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 1.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 1.6}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    // The Runs tab: the first run is charted, its metric picked, the last sample said.
    click(&mut app, place(&grid, "Runs", false));
    let text = until(&mut app, "the Runs view", |t| {
        t.contains("Step 5 · loss 0.5")
    })
    .text();
    assert!(text.contains("TIGER, reproduced"), "{text}");
    // The keys move the sample, and the readout says each exact one.
    for (key, said) in [
        (
            cellix_input::Command::Move(cellix_input::Direction::Top, false),
            "Step 1 · loss 1",
        ),
        (
            cellix_input::Command::Move(cellix_input::Direction::Right, false),
            "Step 2 · loss 0.8",
        ),
        (
            cellix_input::Command::Move(cellix_input::Direction::Bottom, false),
            "Step 5 · loss 0.5",
        ),
    ] {
        app.run(key);
        let text = until(&mut app, said, |t| t.contains(said)).text();
        let _ = text;
    }
    // A second run pinned: its line stands on the picked one's axes, and the readout says
    // its value at the same step — the later line's, where a step was said twice.
    let (x, y) = list_row(&screen(&app), "Item text IDs");
    click(&mut app, (x + 2, y));
    until(&mut app, "b-text charted", |t| {
        t.contains("Step 3 · loss 1.6")
    });
    // The pointer on another row shows its Pin; a press pins it beside the picked run.
    // The legend names only the picked run yet, so the row's full name is its own.
    let (px, py) = list_row(&screen(&app), "TIGER, reproduced");
    point_at(&mut app, px + 2, py);
    let (x, y) = place(&screen(&app), "Pin", false);
    click(&mut app, (x + 1, y));
    let text = until(&mut app, "the pinned run's value", |t| {
        t.contains("TIGER, reproduced 0.65")
    })
    .text();
    assert!(text.contains("Item text IDs"), "{text}");
    // The status line covers both charted runs, each in words: the picked run leads,
    // the pinned one follows.
    assert!(
        text.contains("Item text IDs: loss falls 2 → 1.6"),
        "the picked run's trend leads the status line:\n{text}"
    );
    assert!(
        text.contains("TIGER, reproduced: loss falls 1 → 0.5"),
        "the pinned run's trend joins the status line:\n{text}"
    );
    // Picked again, the five-sample run at step 4: the pinned three-sample run has no
    // value there, and the readout says so rather than invent one.
    // The legend now says the full name too, so the press finds the row that carries
    // the Unpin, and its name's first letter.
    let grid = screen(&app);
    let py = (0..grid.height())
        .find(|y| {
            grid.row_text(*y).contains("TIGER, reproduced") && grid.row_text(*y).contains("Unpin")
        })
        .unwrap_or_else(|| panic!("the pinned row isn't drawn:\n{}", grid.text()));
    let px = grid.row_text(py).find("TIGER, reproduced").unwrap() as u16;
    click(&mut app, (px + 2, py));
    point_at(&mut app, 1, 1);
    until(&mut app, "a-tiger picked again", |t| {
        t.contains("Step 5 · loss 0.5")
    });
    app.run(cellix_input::Command::Move(
        cellix_input::Direction::Left,
        false,
    ));
    until(&mut app, "the missing value said", |t| {
        t.contains("Item text IDs: no value at this step")
    });
    // A run with one sample charts that point alone: the cell tier fills its bucket
    // column, and the readout says the step and value.
    let (x, y) = place(&screen(&app), "Bigger IDs", false);
    click(&mut app, (x + 2, y));
    let grid = until(&mut app, "the one-sample run", |t| {
        t.contains("Step 10 · loss 0.9")
    });
    assert!(
        (0..grid.width()).any(|gx| (0..grid.height()).any(|gy| grid.cell(gx, gy).symbol == "█")),
        "the one sample fills a cell-tier bucket:\n{}",
        grid.text()
    );
    // A run with no history says so rather than inventing a line, in the view's own
    // words and in the status line.
    let (x, y) = place(&screen(&app), "Plain vanilla", false);
    click(&mut app, (x + 2, y));
    let text = until(&mut app, "no history said", |t| {
        t.contains("No step history recorded")
    })
    .text();
    assert!(
        text.contains("Plain vanilla: no step history"),
        "the status line says the run has no steps:\n{text}"
    );
    // A file that grows while its run is picked is followed: the poll reads the new
    // line, and the chart takes it without another press.
    write(
        "runs/d-plain/history.jsonl",
        "{\"step\": 1, \"metrics\": {\"loss\": 2.0}}\n",
    );
    until(&mut app, "the grown history", |t| {
        t.contains("Step 1 · loss 2")
    });
    // Tab walks the pick through the runs, past the published rows; Shift+Tab walks it
    // back, and the chart follows the keys.
    app.run(cellix_input::Command::Outdent);
    until(&mut app, "the keyed pick", |t| {
        t.contains("Step 10 · loss 0.9")
    });
    app.run(cellix_input::Command::Indent);
    until(&mut app, "Tab back to the last", |t| {
        t.contains("Step 1 · loss 2")
    });
    // The one-sample run's status says the sample alone, no invented trend; and the
    // going run's numbers, against the best by the metric's own direction, are
    // provisional, never "behind" when they're ahead.
    let text = screen(&app).text();
    assert!(
        !text.contains("holds"),
        "one sample makes no trend:\n{text}"
    );
    let (x, y) = list_row(&screen(&app), "Bigger IDs");
    click(&mut app, (x + 2, y));
    let text = until(&mut app, "the going run's status", |t| {
        t.contains("ahead of")
    })
    .text();
    assert!(
        text.contains("so far") && !text.contains("metrics behind"),
        "the going run's numbers are provisional, and ahead stays ahead:\n{text}"
    );
}

/// A published row pressed charts nothing: its numbers stand in the reference alone,
/// and Tab from it reaches the first run.
#[test]
fn a_published_row_pressed_offers_no_chart_and_tab_reaches_the_runs() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    // With no histories written, the first run says so; the published row says to pick
    // a run instead, since published numbers have no steps.
    until(&mut app, "the first run", |t| {
        t.contains("No step history recorded")
    });
    let (x, y) = place(&screen(&app), "SASRec", false);
    click(&mut app, (x, y));
    until(&mut app, "the published row", |t| {
        t.contains("Pick a run to chart its history.")
    });
    app.run(cellix_input::Command::Indent);
    until(&mut app, "Tab to the runs", |t| {
        t.contains("No step history recorded")
    });
}

#[test]
fn compass_runs_pages_long_lists_without_losing_the_selected_chart() {
    let dir = research_project();
    let references: Vec<_> = (0..28)
        .map(|i| {
            serde_json::json!({
                "name": format!("Paper {i:02} on multilingual candidate retrieval"),
                "source": format!("Proceedings {i:02}"),
                "metrics": {"Recall@10": 0.125}
            })
        })
        .collect();
    fs::write(
        dir.path().join("runs/reference.json"),
        serde_json::to_vec(&references).unwrap(),
    )
    .unwrap();
    for (folder, value) in [("a-tiger", 1), ("b-text", 2), ("c-big", 3)] {
        fs::write(
            dir.path().join("runs").join(folder).join("history.jsonl"),
            format!("{{\"step\":48,\"metrics\":{{\"loss\":{value}}}}}\n"),
        )
        .unwrap();
    }
    for width in [100, 170] {
        let mut app = App::new(dir.path().to_path_buf(), (width, 40));
        let grid = track_research(&mut app);
        click(&mut app, place(&grid, "Runs", false));
        let grid = until(&mut app, "first measured run and chart", |t| {
            t.contains("Step 48 · loss 1")
        });
        assert!(grid.text().contains("YOUR RUNS"), "{}", grid.text());
        app.run(cellix_input::Command::Indent);
        let grid = screen(&app);
        assert!(grid.text().contains("Step 48 · loss 2"), "{}", grid.text());
        let (x, y) = list_row(&grid, "Bigger IDs");
        click(&mut app, (x, y));
        let grid = screen(&app);
        assert!(grid.text().contains("Step 48 · loss 3"), "{}", grid.text());
        let (x, y) = list_row(&grid, "Bigger IDs");
        app.handle(Event::Mouse(MouseEvent {
            kind: MouseKind::ScrollUp,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
        let mut grid = screen(&app);
        assert!(grid.text().contains("Step 48 · loss 3"));
        assert!(
            !grid.text().contains("Running · 40%"),
            "wheel moved list independently: {}",
            grid.text()
        );
        while grid.text().contains("Previous") {
            click(&mut app, place(&grid, "Previous", false));
            let next = screen(&app);
            assert_ne!(next.text(), grid.text(), "list paging stopped responding");
            grid = next;
        }
        // A comparison in the chart summary can also name Paper 00. Press the
        // published list row, where the model and its separate status are together.
        let y = (0..grid.height())
            .find(|&y| {
                let row = grid.row_text(y);
                row.split_once("Published")
                    .is_some_and(|(label, _)| label.contains("Paper 00") && label.ends_with(' '))
            })
            .unwrap_or_else(|| {
                panic!(
                    "no distinct label and status for Paper 00:\n{}",
                    grid.text()
                )
            });
        let row = grid.row_text(y);
        let x = row[..row.find("Paper 00").unwrap()].chars().count() as u16;
        click(&mut app, (x, y));
        let grid = until(&mut app, "published evidence", |t| {
            t.contains("Proceedings 00") && t.contains("Recall@10 0.125")
        });
        assert!(!grid.text().contains("Step 48 · loss"), "{}", grid.text());
        app.run(cellix_input::Command::Indent);
        let grid = screen(&app);
        assert!(grid.text().contains("Step 48 · loss 1"), "{}", grid.text());
    }
}

#[test]
fn compass_runs_keeps_distinct_split_names_visible_beside_their_status() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs");
    fs::create_dir(&runs).unwrap();
    let splits = [
        "held-out users",
        "cold-start items",
        "rolling window",
        "full catalog",
    ];
    let rows: Vec<_> = splits
        .iter()
        .map(|split| {
            serde_json::json!({
                "name": format!("Hybrid ranker with stratified evaluation on {split}"),
                "metrics": {"Recall": 0.75}
            })
        })
        .collect();
    fs::write(
        runs.join("reference.json"),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
    for width in [100, 170] {
        let mut app = App::new(dir.path().to_path_buf(), (width, 44));
        let grid = track_research(&mut app);
        click(&mut app, place(&grid, "Runs", false));
        let grid = until(&mut app, "published metrics", |text| {
            text.contains("Recall 0.75")
        });
        for ending in ["users", "items", "window", "catalog"] {
            assert!(
                (0..grid.height()).any(|y| {
                    let row = grid.row_text(y);
                    row.split_once("Published").is_some_and(|(label, _)| {
                        label.contains("Hybrid")
                            && label.contains('…')
                            && label.trim_end().ends_with(ending)
                    })
                }),
                "missing {ending} in a list label:\n{}",
                grid.text()
            );
        }
    }
}

#[test]
fn compass_runs_opens_and_walks_a_reference_only_project() {
    let dir = research_project();
    for run in ["a-tiger", "b-text", "c-big"] {
        fs::rename(dir.path().join("runs").join(run), dir.path().join(run)).unwrap();
    }
    let mut app = App::new(dir.path().to_path_buf(), (110, 42));
    let grid = track_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    let grid = until(&mut app, "published values on opening", |t| {
        t.contains("Kang and McAuley 2018")
    });
    assert!(
        grid.text().contains("No step history recorded"),
        "{}",
        grid.text()
    );
    app.run(cellix_input::Command::Indent);
    assert!(screen(&app).text().contains("Rajput et al. 2023"));
    app.run(cellix_input::Command::Outdent);
    assert!(screen(&app).text().contains("Kang and McAuley 2018"));
}

/// A narrow page stacks the list above the chart, and both stand whole.
#[test]
fn a_narrow_page_lists_the_runs_above_the_chart() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (80, 44));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    let grid = until(&mut app, "the Runs view", |t| {
        t.contains("Step 5 · loss 0.5")
    });
    let (_, list_y) = place(&grid, "SASRec", false);
    let (_, said_y) = place(&grid, "Step 5 · loss 0.5", false);
    assert!(
        list_y < said_y,
        "the list stands above the chart's words:\n{}",
        grid.text()
    );
    // The status line wraps at its own seams on a narrow page: the charted metric's
    // own number stands first, and what won't fit is said whole as a count.
    let text = grid.text();
    assert!(
        text.contains("TIGER, reproduced: loss falls 1 → 0.5"),
        "the trend leads the status line:\n{text}"
    );
    assert!(
        text.contains("loss 1.25 best"),
        "the charted metric's final number stands first:\n{text}"
    );
    let tail_row = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("+"))
        .unwrap_or_else(|| panic!("the +N more tail isn't drawn:\n{text}"));
    let said = grid.row_text(tail_row);
    let row = said.trim_end();
    assert!(
        row.ends_with("more"),
        "the tail says itself whole:\n{row}\n{text}"
    );
}

/// A two-point ramp fills every column between its ends: the cell tier's buckets join
/// consecutive samples, so a sparse pair still reads as a line.
#[test]
fn a_two_point_ramp_fills_every_column_between_its_ends() {
    let dir = research_project();
    let path = dir.path().join("runs/a-tiger/history.jsonl");
    fs::write(
        path,
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    )
    .unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    let grid = until(&mut app, "the ramp", |t| t.contains("Step 5 · loss 0.5"));
    // The picked line's glyphs, column by column: from the first to the last, none
    // skipped.
    let columns: Vec<u16> = (0..grid.width())
        .filter(|c| (0..grid.height()).any(|r| grid.cell(*c, r).symbol == "█"))
        .collect();
    assert!(
        columns.len() >= 3,
        "the ramp spans columns:\n{}",
        grid.text()
    );
    for pair in columns.windows(2) {
        assert_eq!(
            pair[0] + 1,
            pair[1],
            "no column is skipped:\n{}",
            grid.text()
        );
    }
}

/// A run's place in the list may move as the project's files change; the pick holds
/// the run itself, by its folder.
#[test]
fn a_pick_holds_its_run_as_the_rows_reorder() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 0.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 0.7}}\n",
        ),
    );
    write(
        "runs/b-text/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 2.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 1.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 1.6}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the picked run", |t| {
        t.contains("Step 3 · loss 0.7")
    });
    // The second run pinned: its row's Pin, on hover; both identities must hold
    // through a reshuffle.
    let (px, py) = list_row(&screen(&app), "Item text IDs");
    point_at(&mut app, px + 2, py);
    let (x, y) = place(&screen(&app), "Pin", false);
    click(&mut app, (x + 1, y));
    until(&mut app, "the pinned run", |t| {
        t.contains("Item text IDs 1.6")
    });
    // A new run whose folder sorts first reshuffles the rows: the pick and the pin
    // stay on their runs, not on the rows' new owners.
    write(
        "runs/0-new/results.json",
        r#"{"method": "A brand new run", "status": "done", "metrics": {"loss": 0.2}}"#,
    );
    write(
        "runs/0-new/history.jsonl",
        "{\"step\": 1, \"metrics\": {\"loss\": 0.2}}\n",
    );
    // Committed, so the compass's reader sees the change and reads the rows again.
    git(dir.path(), &["add", "-A"], now_secs());
    git(dir.path(), &["commit", "-qm", "Add a new run"], now_secs());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.poll();
        let fresh = app
            .compass
            .projects
            .iter()
            .any(|p| p.research.as_ref().is_some_and(|r| r.runs.len() == 4));
        if fresh {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the reader never re-read the commit"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let grid = until(&mut app, "the rows reordered", |t| {
        t.contains("A brand new run") && t.contains("Step 3 · loss 0.7")
    });
    // The rows really moved: the new run stands above the picked run's list row
    // (the legend says the full name too, so the rows are the ones with their state).
    let list_row = |words: &str| -> u16 {
        (0..grid.height())
            .find(|y| grid.row_text(*y).contains(words) && grid.row_text(*y).contains("Done"))
            .unwrap_or_else(|| panic!("{words:?}'s list row isn't drawn:\n{}", grid.text()))
    };
    assert!(
        list_row("A brand new run") < list_row("TIGER, reproduced"),
        "the new run sorts first:\n{}",
        grid.text()
    );
    // And the pinned run is still beside the picked one, by name.
    assert!(
        grid.text().contains("TIGER, reproduced · Item text IDs"),
        "the legend holds both runs:\n{}",
        grid.text()
    );
}

/// A chart follows its run's growing file until a key holds a step; then new samples
/// leave it where it stands.
#[test]
fn a_chart_follows_its_run_until_a_key_holds_a_step() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 0.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 0.7}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the last sample", |t| {
        t.contains("Step 3 · loss 0.7")
    });
    // An appended line moves the readout to it, without a press.
    let path = dir.path().join("runs/a-tiger/history.jsonl");
    let mut log = fs::read_to_string(&path).unwrap();
    log.push_str("{\"step\": 4, \"metrics\": {\"loss\": 0.6}}\n");
    fs::write(&path, log).unwrap();
    until(&mut app, "the new last sample", |t| {
        t.contains("Step 4 · loss 0.6")
    });
    // A key holds a step; further samples leave the readout there.
    app.run(cellix_input::Command::Move(
        cellix_input::Direction::Left,
        false,
    ));
    until(&mut app, "the held step", |t| {
        t.contains("Step 3 · loss 0.7")
    });
    let mut log = fs::read_to_string(&path).unwrap();
    log.push_str("{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n");
    fs::write(&path, log).unwrap();
    // The new sample is read though — the axis says the run reached step 5 — while
    // the readout stays on the held step 3, in the same frame.
    until(&mut app, "the axis follows the appended sample", |t| {
        t.contains("Step 5") && t.contains("Step 3 · loss 0.7") && !t.contains("Step 5 · loss")
    });
}

/// A pinned run without the chart's metric says so in words, rather than describing
/// metrics the chart isn't drawing for it.
#[test]
fn a_pinned_run_without_the_charted_metric_says_so() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    write(
        "runs/c-big/history.jsonl",
        "{\"step\": 1, \"metrics\": {\"train/loss\": 0.9}}\n",
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the chart", |t| t.contains("Step 5 · loss 0.5"));
    let (px, py) = list_row(&screen(&app), "Bigger IDs");
    point_at(&mut app, px + 2, py);
    let (x, y) = place(&screen(&app), "Pin", false);
    click(&mut app, (x + 1, y));
    until(&mut app, "the missing metric said", |t| {
        t.contains("Bigger IDs: no loss steps")
    });
}

/// The charted metric's own comparison stands first, even when another metric is
/// best: the run's loss is behind a published number while its recall leads.
#[test]
fn the_charted_metrics_comparison_stands_first() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/reference.json",
        r#"[{"name": "SASRec", "source": "Kang and McAuley 2018", "metrics": {"Recall@10": 0.0605, "loss": 0.9}}]"#,
    );
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    let text = until(&mut app, "the status", |t| {
        t.contains("loss 1.25 behind SASRec's 0.9")
    })
    .text();
    assert!(
        text.find("loss 1.25 behind SASRec's 0.9") < text.find("Recall@10 0.0701 best"),
        "the charted metric's comparison leads the rest:\n{text}"
    );
}

/// A run name longer than the row still leaves the tail whole: clauses that wrap are
/// re-checked against the row they land on.
#[test]
fn a_long_run_name_still_leaves_the_tail_whole() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/results.json",
        r#"{"method": "A run whose name goes on and on and on and on and on", "status": "done", "metrics": {"Recall@10": 0.0701, "NDCG@10": 0.0350, "loss": 1.25}, "note": "three numbers per ID"}"#,
    );
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (80, 44));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    let grid = until(&mut app, "the status", |t| t.contains("loss falls 1 → 0.5"));
    let text = grid.text();
    let tail_row = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("+"))
        .unwrap_or_else(|| panic!("the +N more tail isn't drawn:\n{text}"));
    let said = grid.row_text(tail_row);
    let row = said.trim_end();
    assert!(
        row.ends_with("more"),
        "the tail says itself whole even under a long name:\n{row}\n{text}"
    );
}

/// A page scrolled past the chart's top still draws the chart's foot: the rows and
/// the readout stay, however the page moved.
#[test]
fn a_scrolled_page_keeps_drawing_the_charts_foot() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 0.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 0.7}}\n",
            "{\"step\": 4, \"metrics\": {\"loss\": 0.6}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 40));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the chart", |t| t.contains("Step 5 · loss 0.5"));
    // The page scrolled so the chart's top is gone; its foot still draws.
    if let Some(page) = &mut app.compass_page {
        page.top = 14;
    }
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        text.contains("Step 5 · loss 0.5"),
        "the readout stays once the chart's top is scrolled away:\n{text}"
    );
    assert!(
        (0..grid.width()).any(|c| (0..grid.height()).any(|r| grid.cell(c, r).symbol == "█")),
        "the chart's visible rows still fill:\n{text}"
    );
}

/// A page scrolled by N rows moves the same sample exactly N rows: the plot's geometry
/// is its own, wherever the page put it. A plot fully off the page draws nothing, and a
/// pointer beside the plot but outside it never overrides the held step.
#[test]
fn a_scrolled_page_moves_the_same_sample_by_the_scroll() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 2, \"metrics\": {\"loss\": 0.8}}\n",
            "{\"step\": 3, \"metrics\": {\"loss\": 0.7}}\n",
            "{\"step\": 4, \"metrics\": {\"loss\": 0.6}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 40));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the chart", |t| t.contains("Step 5 · loss 0.5"));
    // The last sample's glyph, in the plot's last column: its row, before and after
    // a scroll of 10, moves by exactly 10.
    let last_glyph_row = |app: &App| -> u16 {
        let grid = screen(app);
        let column = (0..grid.width())
            .rev()
            .find(|c| (0..grid.height()).any(|r| grid.cell(*c, r).symbol == "█"))
            .unwrap_or_else(|| panic!("the picked line isn't drawn:\n{}", grid.text()));
        (0..grid.height())
            .rev()
            .find(|r| grid.cell(column, *r).symbol == "█")
            .unwrap_or_else(|| panic!("the last sample's glyph isn't drawn:\n{}", grid.text()))
    };
    let before = last_glyph_row(&app);
    if let Some(page) = &mut app.compass_page {
        page.top = 10;
    }
    let after = last_glyph_row(&app);
    assert_eq!(
        before.saturating_sub(after),
        10,
        "the sample moves by the scroll, not to the page's top"
    );
    assert!(
        screen(&app).text().contains("Step 5 · loss 0.5"),
        "the readout stays while the plot's top is off"
    );
    // The plot fully off the page draws nothing; the pointer beside it changes nothing.
    if let Some(page) = &mut app.compass_page {
        page.top = 40;
    }
    let grid = screen(&app);
    assert!(
        !(0..grid.width()).any(|c| (0..grid.height()).any(|r| grid.cell(c, r).symbol == "█")),
        "a plot fully off the page draws no glyphs:\n{}",
        grid.text()
    );
    // Every step of the scroll, a plot just above the sheet never writes into the
    // window's header rows.
    let header_through = {
        let grid = screen(&app);
        (0..grid.height())
            .find(|r| grid.row_text(*r).contains("FROM THE PAPERS"))
            .map_or(0, |r| r.saturating_sub(1))
    };
    for scroll in 10..=25 {
        if let Some(page) = &mut app.compass_page {
            page.top = scroll;
        }
        let grid = screen(&app);
        let stray = (0..grid.width()).any(|c| {
            (0..=header_through).any(|r| {
                let symbol = &grid.cell(c, r).symbol;
                symbol == "█" || symbol == "▒"
            })
        });
        assert!(
            !stray,
            "a chart just above the sheet wrote into the header at scroll {scroll}:\n{}",
            grid.text()
        );
    }
    if let Some(page) = &mut app.compass_page {
        page.top = 0;
    }
    // A key holds step 3; a pointer at the legend's row, beside the plot, doesn't move
    // the readout off it.
    app.run(cellix_input::Command::Move(
        cellix_input::Direction::Top,
        false,
    ));
    app.run(cellix_input::Command::Move(
        cellix_input::Direction::Right,
        false,
    ));
    app.run(cellix_input::Command::Move(
        cellix_input::Direction::Right,
        false,
    ));
    until(&mut app, "the held step", |t| {
        t.contains("Step 3 · loss 0.7")
    });
    let (lx, ly) = place(&screen(&app), "TIGER, reproduced", false);
    point_at(&mut app, lx + 30, ly);
    let text = screen(&app).text();
    assert!(
        text.contains("Step 3 · loss 0.7"),
        "a pointer outside the plot leaves the held step:\n{text}"
    );
}

/// On the pixel tier a two-point ramp draws a strip in every interior column, not only
/// at its ends.
#[test]
fn a_two_point_ramp_draws_interior_strips_on_the_pixel_tier() {
    let dir = research_project();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/a-tiger/history.jsonl",
        concat!(
            "{\"step\": 1, \"metrics\": {\"loss\": 1.0}}\n",
            "{\"step\": 5, \"metrics\": {\"loss\": 0.5}}\n",
        ),
    );
    let mut app = App::new(dir.path().to_path_buf(), (170, 48));
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 50)));
    track_research(&mut app);
    let grid = open_research(&mut app);
    click(&mut app, place(&grid, "Runs", false));
    until(&mut app, "the ramp", |t| t.contains("Step 5 · loss 0.5"));
    // The strips are the accent panels narrower than a cell: one in every column the
    // ramp crosses, so the interior isn't empty.
    // Paint bounds are in paint units, a cell being about 17: the strips are the
    // accent panels narrower than half a cell.
    let strips: Vec<i32> = screen(&app)
        .paint
        .iter()
        .filter_map(|paint| match paint {
            cellix_render::Paint::Panel {
                bounds,
                radius,
                fill: Some(fill),
                ..
            } if *radius == 0 && bounds.w < 9 && *fill == app.theme().accent => Some(bounds.x),
            _ => None,
        })
        .collect();
    assert!(
        strips.len() >= 3,
        "the ramp's interior strips are drawn:\n{}",
        screen(&app).text()
    );
    let (least, most) = strips
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
    assert!(
        most - least > 340,
        "the strips span the plot, not only its ends: {least}..{most}"
    );
}

/// Failed, provisional and undocumented outcomes keep their observed metrics. Only
/// a successful finish qualifies a run for the sidebar count or a winning number.
#[test]
fn compass_ranks_only_completed_research_runs() {
    let dir = research_project();
    for (name, data) in [
        (
            "failed",
            r#"{"status":"failed","finished":1764590400,"loss":0.11}"#,
        ),
        (
            "unknown",
            r#"{"status":"aborted","finished":1764590400,"loss":0.12}"#,
        ),
        ("unreported", r#"{"loss":0.13}"#),
        ("evaluating", r#"{"progress":100,"loss":0.14}"#),
        ("ended", r#"{"finished":1764590400,"loss":1.11}"#),
    ] {
        let path = dir.path().join("runs").join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("results.json"), data).unwrap();
    }
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    let side = track_research(&mut app);
    assert!(side.text().contains("3 of 8 runs done"), "{}", side.text());
    let grid = open_research(&mut app);
    for (value, final_best) in [
        ("0.1100", false),
        ("0.1200", false),
        ("0.1300", false),
        ("0.1400", false),
        ("1.11", true),
    ] {
        let (x, y) = place(&grid, value, true);
        assert_eq!(grid.cell(x, y).style.bold, final_best, "{value}");
    }
    assert!(grid.text().contains("Running · 100%"));
    click(&mut app, place(&grid, "Runs", false));
    let grid = until(&mut app, "Runs", |text| {
        text.contains("No step history recorded")
    });
    let (x, y) = place(&grid, "failed", true);
    click(&mut app, (x + 1, y));
    let grid = until(&mut app, "failed run's observed history", |text| {
        text.contains("failed: no step history")
    });
    assert!(!grid.text().contains("finals:"), "{}", grid.text());
}

/// The results table: the published rows with their sources, then the runs; a column a
/// metric, the reference file's first; the best final number of each column in bold, lower
/// for the loss; a running row's progress and no bold for its better numbers; a dash where
/// a row has no number. A row pressed shows its detail, and a running one offers a to-do.
#[test]
fn the_results_table_bolds_the_best_and_a_row_shows_its_detail() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    track_research(&mut app);
    let grid = open_research(&mut app);
    let text = grid.text();
    for words in [
        "FROM THE PAPERS",
        "SASRec",
        "Kang and McAuley 2018",
        "Rajput et al. 2023",
        "YOUR RUNS",
        "TIGER, reproduced",
        "Done",
        "Running · 40%",
        "loss ↓",
        "—",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    let header = place(&grid, "Recall@10", true).1;
    let row = grid.row_text(header);
    let (recall, ndcg, loss) = (
        row.find("Recall@10").unwrap(),
        row.find("NDCG@10").unwrap(),
        row.find("loss").unwrap(),
    );
    assert!(
        recall < ndcg && ndcg < loss,
        "the reference file's order: {row}"
    );
    let bold = |words: &str| {
        let (x, y) = place(&grid, words, true);
        grid.cell(x, y).style.bold
    };
    assert!(bold("0.0701"), "the best final Recall@10 is bold");
    assert!(bold("0.0401"), "the best NDCG@10 is bold");
    assert!(bold("1.25"), "the lowest loss is bold");
    assert!(!bold("0.0900"), "a running row's number isn't final");
    assert!(!bold("0.0648"), "a published row that isn't best");

    click(&mut app, place(&grid, "Bigger IDs", true));
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Your run, 40% of the way.",
        "Read from runs/c-big/results.json",
        "Open results.json",
        "View history",
        "Add a To-do",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    click(&mut app, place(&grid, "Add a To-do", false));
    let items = cellix_review::todos::list(dir.path());
    assert!(
        items
            .iter()
            .any(|i| i.text == "Check the run \"Bigger IDs\" once it finishes"),
        "{items:?}"
    );
    // The detail's View history opens the Runs view with that run picked: no history
    // file here, so the view says so for it.
    click(&mut app, place(&grid, "View history", false));
    until(&mut app, "the run's history", |t| {
        t.contains("No step history recorded")
    });
}

/// Keep the data and its source under the same labels when inspecting a deep result.
/// The pinned label band has no row action, and it leaves with the results table.
#[test]
fn compass_research_keeps_column_labels_while_opening_a_deep_result() {
    check_compass_research_keeps_column_labels_while_opening_a_deep_result(false);
}

#[test]
fn state_compass_research_keeps_column_labels_while_opening_a_deep_result() {
    check_compass_research_keeps_column_labels_while_opening_a_deep_result(true);
}

fn check_compass_research_keeps_column_labels_while_opening_a_deep_result(state_window: bool) {
    use cellix_input::{Key, KeyEvent};
    let dir = research_project();
    let refs: Vec<_> = (0..48)
        .map(|n| {
            serde_json::json!({
                "name": format!("Hybrid retrieval study evaluated against archived split {n:02}"),
                "source": format!("Proceedings {n:02}"),
                "metrics": {"Recall": 0.125},
            })
        })
        .collect();
    fs::write(
        dir.path().join("runs/reference.json"),
        serde_json::to_vec(&refs).unwrap(),
    )
    .unwrap();
    let sections = (0..35)
        .map(|n| format!("\\section{{Section {n:02}}}\nText.\n"))
        .collect::<String>();
    fs::write(dir.path().join("paper/main.tex"), sections).unwrap();
    for width in [100, 170] {
        let mut app = App::new(dir.path().to_path_buf(), (width, 32));
        let sidebar = {
            if state_window {
                app.route.set(true);
            }
            track_research(&mut app)
        };
        click(&mut app, place(&sidebar, "Research", true));
        let mut grid = screen(&app);
        for _ in 0..55 {
            if grid.text().contains("Proceedings 28") {
                break;
            }
            app.handle(Event::Key(KeyEvent::plain(Key::Down)));
            grid = screen(&app);
        }
        let (source, row) = place(&grid, "Proceedings 28", false);
        let (col, header) = place(&grid, "Model", false);
        assert!(
            header < row && grid.row_text(header).contains("Where from"),
            "{}",
            grid.text()
        );
        assert!(
            !grid.text().contains("Table 1 · Results"),
            "the original header should have scrolled away"
        );
        let text = grid.row_text(row);
        assert!(text.contains("›") && text.contains("split 28"), "{text}");
        click(&mut app, (col, header));
        if state_window {
            assert!(state::page(&app).row.is_none());
        } else {
            assert!(app.compass_page.as_ref().unwrap().row.is_none());
        }
        click(&mut app, (source, row));
        let grid = screen(&app);
        for words in [
            "Proceedings 28",
            "Recall 0.125",
            "Where from",
            "Open reference.json",
        ] {
            assert!(
                grid.text().contains(words),
                "{words} missing:\n{}",
                grid.text()
            );
        }
        // The labels stay with the data, not above the manuscript.
        for _ in 0..5 {
            app.handle(Event::Key(KeyEvent::plain(Key::PageDown)));
        }
        let text = screen(&app).text();
        assert!(
            text.contains("Section 34") && !text.contains("Where from"),
            "{text}"
        );
    }
}

/// The manuscript: every section with how far it has got, one an agent said is behind; a
/// press opens a section's file at its heading, and a draft or one not started offers a
/// to-do naming it.
#[test]
fn the_manuscript_shows_each_sections_state_and_opens_it_at_its_line() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    track_research(&mut app);
    let grid = open_research(&mut app);
    let text = grid.text();
    for words in [
        "The manuscript",
        "paper/main.tex · 1 of 5 sections written",
        "Introduction",
        "Written",
        "Out of date",
        "Draft",
        "Not started",
        "200 words",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    let state = |name: &str| {
        let y = place(&grid, name, true).1;
        grid.row_text(y)
    };
    assert!(state("Related work").contains("Out of date"));
    assert!(state("Method").contains("Draft"));
    assert!(state("Conclusion").contains("Not started"));
    assert!(state("Conclusion").contains("Add a To-do"));
    assert!(!state("Introduction").contains("Add a To-do"));

    // A to-do for the conclusion, from its row's button.
    let y = place(&grid, "Conclusion", true).1;
    let row = grid.row_text(y);
    let x = row[..row.find("Add a To-do").unwrap()].chars().count() as u16;
    click(&mut app, (x, y));
    let items = cellix_review::todos::list(dir.path());
    assert!(
        items
            .iter()
            .any(|i| i.text == "Write the Conclusion section"),
        "{items:?}"
    );

    // The method opens in its own file, at its heading.
    let grid = screen(&app);
    click(&mut app, place(&grid, "Method", true));
    let editor = &app.editors[app.active()];
    let path = editor.buffer.path().unwrap().to_path_buf();
    assert!(path.ends_with("paper/method.tex"), "{path:?}");
    let head = editor.selections.primary().head;
    assert_eq!(editor.buffer.rope().char_to_line(head), 0);
}

#[test]
fn compass_opens_the_manuscript_source_from_the_research_view() {
    for width in [100, 170] {
        let dir = research_project();
        let mut app = App::new(dir.path().to_path_buf(), (width, 70));
        track_research(&mut app);
        let grid = open_research(&mut app);
        assert!(
            grid.text()
                .contains("paper/main.tex · 1 of 5 sections written"),
            "{}",
            grid.text()
        );
        click(&mut app, place(&grid, "Open manuscript", true));
        let path = app.editors[app.active()].buffer.path().unwrap();
        assert!(path.ends_with("paper/main.tex"), "{path:?}");
    }

    let dir = research_project();
    fs::rename(dir.path().join("paper"), dir.path().join("archive")).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (100, 70));
    track_research(&mut app);
    let text = open_research(&mut app).text();
    assert!(text.contains("No paper yet"), "{text}");
    assert!(!text.contains("Open manuscript") && !text.contains("Open source"));
}

/// The model name alone supplies no topology. Inspect the declared graph on either
/// width, preserving direction and the link to the original workspace configuration.
#[test]
fn compass_draws_only_declared_model_connections_and_opens_their_configuration() {
    for width in [100, 170] {
        let dir = research_project();
        let root = dir.path();
        fs::remove_dir_all(root.join("paper")).unwrap();
        fs::write(root.join("config.json"), r#"{"architectures":["Decoder"]}"#).unwrap();
        fs::write(root.join("model.json"), r#"{"architecture":{
            "components":[{"id":"tokens","label":"Input tokens"},{"id":"encoder","label":"Encoder"},{"id":"pool","label":"Pooling"}],
            "edges":[{"from":"tokens","to":"encoder"},{"from":"encoder","to":"pool"}]}}"#).unwrap();
        let mut app = App::new(root.to_path_buf(), (width, 70));
        track_research(&mut app);
        let grid = open_research(&mut app);
        let text = grid.text();
        assert!(text.contains("Configured model architecture"), "{text}");
        let line = text
            .lines()
            .find(|line| line.contains("Input tokens"))
            .unwrap();
        assert!(
            line.contains('→') && line.contains("Encoder") && line.contains("Pooling"),
            "{line}"
        );
        assert!(!text.contains("Open config.json"), "{text}");
        click(&mut app, place(&grid, "Open model.json", true));
        assert!(
            app.editors[app.active()]
                .buffer
                .path()
                .unwrap()
                .ends_with("model.json")
        );
    }
}

/// A node several declared paths share stands in one column on every row, and so does
/// the node they join at: the figure reads as one graph, not unrelated lines.
#[test]
fn a_declared_model_figure_lines_up_shared_nodes_by_depth() {
    let dir = research_project();
    let root = dir.path();
    fs::remove_dir_all(root.join("paper")).unwrap();
    fs::write(root.join("model.json"), r#"{"architecture":{
        "components":[{"id":"tokens","label":"Input tokens"},{"id":"encoder","label":"Encoder"},
          {"id":"head","label":"Retrieval head"},{"id":"cls","label":"Classifier"},{"id":"metrics","label":"Metrics"}],
        "edges":[{"from":"tokens","to":"encoder"},{"from":"encoder","to":"head"},
          {"from":"encoder","to":"cls"},{"from":"head","to":"metrics"},{"from":"cls","to":"metrics"}]}}"#).unwrap();
    let mut app = App::new(root.to_path_buf(), (170, 70));
    track_research(&mut app);
    let text = open_research(&mut app).text();
    let column = |line: &str, word: &str| line.find(word).map(|at| line[..at].chars().count());
    let rows: Vec<_> = text.lines().filter(|l| l.contains("Encoder")).collect();
    assert_eq!(rows.len(), 3, "{text}");
    let encoder: Vec<_> = rows.iter().map(|l| column(l, "Encoder")).collect();
    assert!(
        encoder.iter().all(|c| c.is_some() && *c == encoder[0]),
        "{text}"
    );
    let metrics: Vec<_> = rows.iter().filter_map(|l| column(l, "Metrics")).collect();
    assert_eq!(metrics.len(), 2, "{text}");
    assert_eq!(metrics[0], metrics[1], "{text}");
    for row in &rows[1..] {
        let after = column(row, "Encoder").unwrap() + "Encoder".len();
        let arrow = row.chars().skip(after).position(|c| c == '→');
        assert!(arrow.is_some(), "{row}");
    }
}

/// A figure: its caption, and where there are no pixels a button that opens its picture,
/// found as LaTeX finds it.
#[test]
fn a_figure_shows_its_caption_and_opens_its_picture() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    track_research(&mut app);
    let grid = open_research(&mut app);
    let text = grid.text();
    for words in [
        "Figures",
        "Figure 1 · The model as built",
        "paper/figs/arch.png",
        "[Open]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    click(&mut app, place(&grid, "[Open]", true));
    let shown = app.dock.pdf.as_ref().map(|view| view.path.clone());
    assert!(
        shown
            .as_ref()
            .is_some_and(|p| p.ends_with("paper/figs/arch.png")),
        "{shown:?}"
    );
}

/// On All projects, what a project has, counted, runs as far as the row has room, where it
/// was cut at the name's column.
#[test]
fn all_projects_gives_a_projects_counts_their_room() {
    let (_dir, mut spaces) = tracked_window((170, 50));
    spaces.app_mut().run(Command::CompassAllProjects);
    spaces.poll();
    let text = window_screen(&spaces).text();
    assert!(
        text.contains("Product · 1 release · 2 decisions and changes · 1 not confirmed"),
        "{text}"
    );
}

// ---------------------------------------------------------------------------------------
// Catching up on a project's history

/// A stand-in for the person's agent, started for a catch-up: it says it's up, and given its
/// work it writes two notes as `cellix compass note --at … --from …` writes them, a day in
/// March and a commit's, under the catch-up its environment names, and says so. The work
/// reaches it as its first argument, as Claude Code takes its first prompt, or typed in as it
/// comes. It never reports through hooks: the tests say what its hooks would.
#[cfg(unix)]
const CATCH_UP_AGENT: &str = r#"#!/bin/sh
printf 'stand-in up as %s for %s\n' "$CELLIX_AGENT" "$CELLIX_COMPASS_CATCH_UP"
note() {
  mkdir -p .cellix
  printf '{"kind":"dropped","at":1772452800000,"id":"n1aaaaaa","title":"Dropped syncing over SSH","why":"Most people had no keys set up","by":"%s","from":"3f2a91c","catch_up":"%s"}\n' "$CELLIX_AGENT" "$CELLIX_COMPASS_CATCH_UP" >> .cellix/compass.jsonl
  printf '{"kind":"change","at":1773489600000,"id":"n2bbbbbb","title":"Search waits until sync is done","why":"Sync bugs blocked the beta","by":"%s","from":"docs/PLAN.md:3","catch_up":"%s"}\n' "$CELLIX_AGENT" "$CELLIX_COMPASS_CATCH_UP" >> .cellix/compass.jsonl
  printf 'noted two\n'
}
for last do :; done
case "$last" in
  "Catch Compass up"*) note ;;
  "") ;;
  *) printf 'argv: %s\n' "$last" ;;
esac
while IFS= read -r line; do
  case "$line" in
    "Catch Compass up"*) note ;;
    *) printf 'got: %s\n' "$line" ;;
  esac
done
"#;

/// The project, with the stand-in as the person's Claude Code: found on the window's own
/// PATH, and run in its place.
#[cfg(unix)]
fn catch_up_project(size: (u16, u16)) -> (TempDir, App) {
    let dir = project();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let agent = bin.join("claude");
    crate::test_program::write_program(&agent, CATCH_UP_AGENT).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), size);
    app.side_path = Some(bin.clone().into_os_string());
    app.agent_program = Some(agent.display().to_string());
    app.team.quiet = Duration::from_millis(100);
    (dir, app)
}

/// What the catch-up agent's hooks would say.
#[cfg(unix)]
fn agent_says(app: &mut App, state: cellix_agent::AgentState, detail: &str) {
    app.serve(cellix_agent::Request::Agent(cellix_agent::AgentEvent {
        session: "s-catch-up".into(),
        agent: "Claude Code".into(),
        state,
        detail: detail.into(),
        folder: String::new(),
        pid: None,
        transcript: String::new(),
        name: "catch-up".into(),
        prompt: String::new(),
        by: None,
    }));
}

/// What the catch-up agent's terminal shows.
#[cfg(unix)]
fn agent_screen(app: &App) -> String {
    let index = app.member_index("catch-up").expect("the catch-up's tab");
    app.dock.sessions[index].lines().concat()
}

/// Polls until the catch-up's agent shows `want`.
#[cfg(unix)]
fn agent_shows(app: &mut App, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let text = agent_screen(app);
        if text.contains(want) {
            return;
        }
        assert!(Instant::now() < deadline, "no {want:?}:\n{text}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Polls until the agent in the tab named `member` shows `want`.
#[cfg(unix)]
fn agent_shows_in(app: &mut App, member: &str, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let text = app
            .member_index(member)
            .map(|i| app.dock.sessions[i].lines().concat())
            .unwrap_or_default();
        if text.contains(want) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no {want:?} in {member}:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A project with history, tracked, is offered a catch-up in the sidebar: what an agent will
/// do in a sentence, Start and Not now. Not now keeps the offer away; the row under This
/// project stays, whatever the offer. A young project with nothing written down isn't
/// offered one, and still has the row.
#[test]
fn an_old_project_is_offered_a_catch_up_and_not_now_keeps_it_away() {
    let dir = project();
    let mut app = App::new(dir.path().to_path_buf(), (160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| {
        t.contains("Catch up on this")
    });
    let text = grid.text();
    for words in ["Your Default agent", "Start", "Not now"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    click(&mut app, place(&grid, "Not now", false));
    app.compass.read();
    let grid = until(&mut app, "kept it away", |t| {
        !t.contains("Catch up on this") && t.contains("THIS PROJECT")
    });
    assert!(grid.text().contains("Catch up with an agent"));
    let lines = model::load(dir.path());
    assert!(
        lines.iter().any(|l| l.kind == "catch_up_later"),
        "{lines:?}"
    );

    let young = tempfile::tempdir().unwrap();
    git(young.path(), &["init", "-q", "-b", "main"], now_secs());
    git(
        young.path(),
        &["config", "user.email", "t@example.com"],
        now_secs(),
    );
    git(young.path(), &["config", "user.name", "T"], now_secs());
    commit(young.path(), "a.txt", "a\n", "Start", 1);
    let mut app = App::new(young.path().to_path_buf(), (160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read it", |t| t.contains("THIS PROJECT"));
    assert!(!grid.text().contains("Catch up on this"));
    assert!(grid.text().contains("Catch up with an agent"));
}

/// Start runs the person's agent in the side pane, in the workspace, with its work as its
/// first argument, as Claude Code takes its first prompt: the skill's "Catching up", with
/// the catch-up named in its environment. It needs no readiness, and nothing is typed in.
/// While it works the card says so, with its tab a press away; its notes carry the catch-up;
/// finished, the card says how many it left, and the row reads "since".
#[test]
#[cfg(unix)]
fn a_catch_up_runs_an_agent_with_the_prompt_and_counts_its_notes() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));

    // The stand-in runs, in front, as Claude Code, with the catch-up named.
    agent_shows(&mut app, "stand-in up as Claude Code for ");
    let started: Vec<model::Line> = model::load(dir.path())
        .into_iter()
        .filter(|l| l.kind == "catch_up")
        .collect();
    assert_eq!(started.len(), 1, "{started:?}");
    let id = started[0].id.clone();
    assert_eq!(started[0].by, "Claude Code");
    assert!(agent_screen(&app).contains(&format!("for {id}")));
    assert_eq!(app.dock.active, app.member_index("catch-up"));
    let grid = until(&mut app, "said it runs", |t| {
        t.contains("Go to Claude Code")
    });
    let text = grid.text();
    for words in ["Catching up", "Claude Code is reading"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("Catch up on this"), "{text}");

    // The work went in with the start itself, as its last argument: the notes are written
    // with no word of being ready and nothing typed into it.
    agent_shows(&mut app, "noted two");
    let screen = agent_screen(&app);
    assert!(
        !screen.contains("got:") && !screen.contains("argv:"),
        "nothing is typed or mislaid:\n{screen}"
    );
    // Its start says the work went in as it started it, and only what its hooks say after
    // that ends the catch-up: a slow machine hears it after the agent's first word, so it's
    // waited for before the agent's turn is played.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.catch_up.as_ref().is_some_and(|run| run.work_sent()) {
        assert!(
            Instant::now() < deadline,
            "its start never said the work went in"
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    agent_says(&mut app, AgentState::Working, "Working");
    app.poll();
    // Its notes are read while it works.
    app.compass.read();
    until(&mut app, "counted its notes so far", |t| {
        t.contains("2 notes so far.")
    });
    // Its turn over, it's finished: the card says what it left, to review together.
    agent_says(&mut app, AgentState::Idle, "Finished");
    // The finish is seen once the team's quiet time has passed, which a slow machine takes
    // more than one poll to reach.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let said = app.message.borrow().clone();
        if said.contains("Claude Code finished catching up: 2 notes wait for you in Compass") {
            break;
        }
        assert!(Instant::now() < deadline, "{said}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let grid = until(&mut app, "said what it left", |t| {
        t.contains("Catch up since") && t.contains("2 notes wait for")
    });
    let text = grid.text();
    for words in [
        "From the catch-up",
        "Read by Claude Code",
        "Review them",
        "Catch up since",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(foot(&grid).contains("1 needs you"), "{}", foot(&grid));
    let ended = model::load(dir.path());
    assert!(
        ended
            .iter()
            .any(|l| l.kind == "catch_up_end" && l.id == id && l.title == "finished"),
        "{ended:?}"
    );
    let notes = model::notes(dir.path());
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes
            .iter()
            .all(|n| n.catch_up.as_deref() == Some(id.as_str()) && !n.confirmed),
        "{notes:?}"
    );

    // Again, it reads only what came after this one.
    let prompt = crate::compass::catch_up_prompt(Some("2026-03-01"));
    assert!(prompt.contains("git log --since=2026-03-01"), "{prompt}");
}

/// The agent's whole turn can be heard before its start says the work went in: a folder's
/// broker types the work in and says so over its socket, on a thread of its own, while the
/// agent's hooks come another way, and a short turn (an error, a quick answer, a loaded
/// machine) is over first. It still finishes, as its turn after the work is what counts, not
/// which word Cellix read first.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_turn_is_heard_before_its_start_answers_still_finishes() {
    use cellix_agent::AgentState;
    let (_dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    let (said, give) = app.catch_up.as_mut().expect("it runs").hold_start();
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    let deadline = Instant::now() + Duration::from_secs(30);
    let start = loop {
        app.poll();
        if let Ok(line) = said.try_recv() {
            break line;
        }
        assert!(Instant::now() < deadline, "its start never answered");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(start.contains("\"task_sent\":true"), "{start}");
    // Its turn, heard whole before the start's word is read.
    agent_says(&mut app, AgentState::Working, "Working");
    app.poll();
    agent_says(&mut app, AgentState::Idle, "Finished");
    app.poll();
    std::thread::sleep(Duration::from_millis(50));
    give.send(start).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.poll();
        let said = app.message.borrow().clone();
        if said.contains("Claude Code finished catching up: 2 notes wait for you") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never finished: {said}\n{}",
            screen(&app).text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    until(&mut app, "said what it left", |t| {
        t.contains("Catch up since") && t.contains("Review them") && !t.contains("Catching up")
    });
}

/// Given the work as it starts, the agent is at it before its tab joins this window, so its
/// start of work can go unheard; its turn's end still finishes the catch-up (it stayed
/// "catching up" for good, and closing its tab then said it hadn't finished). Finished, its
/// tab closes on its own once it's had its turn on the Brief's summary: its notes wait in
/// Compass.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_start_of_work_went_unheard_finishes_and_closes_its_tab() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "noted two");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.catch_up.as_ref().is_some_and(|run| run.work_sent()) {
        assert!(
            Instant::now() < deadline,
            "its start never said the work went in"
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        app.member_index("catch-up").is_some(),
        "its tab is open while it works"
    );
    // No word of working: only its turn's end.
    std::thread::sleep(Duration::from_millis(20));
    agent_says(&mut app, AgentState::Idle, "Finished");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let said = app.message.borrow().clone();
        if said.contains("Claude Code finished catching up: 2 notes wait for you in Compass") {
            break;
        }
        assert!(Instant::now() < deadline, "never finished: {said}");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Asked for the summary, it ends that turn without one: its tab closes all the same.
    agent_shows(&mut app, "got: Write the Compass Brief's summary");
    agent_says(&mut app, AgentState::Working, "Working");
    app.poll();
    agent_says(&mut app, AgentState::Idle, "Finished");
    said(&mut app, "finished without writing the Brief's summary");
    assert_eq!(app.member_index("catch-up"), None, "its tab closed");
    let ended = model::load(dir.path());
    assert!(
        ended
            .iter()
            .any(|l| l.kind == "catch_up_end" && l.title == "finished"),
        "{ended:?}"
    );
    let text = until(&mut app, "said what it left", |t| t.contains("Review them")).text();
    assert!(!text.contains("ended before it finished"), "{text}");
}

/// Try again in a window whose agents the folder's broker runs: the last catch-up's tab was
/// closed, and the new one's agent, called as that one was, only joins this window once the
/// broker has started it. Until then the closed tab is the last one's, not the new one's, so
/// the new catch-up runs on, and isn't said to have stopped before it began.
#[test]
#[cfg(unix)]
fn a_catch_up_tried_again_through_the_broker_isnt_ended_by_the_last_ones_tab() {
    use cellix_agent::AgentState;
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    let index = app.member_index("catch-up").unwrap();
    app.dock.close(index);
    let grid = until(&mut app, "said it stopped", |t| t.contains("Try again"));

    // From here the folder's broker runs the team: a stand-in that takes the start and is
    // still starting the agent.
    app.team.remote = true;
    let socket = cellix_agent::socket_path(app.workspace.root());
    let folder = socket.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
    let _ = fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let (asked, heard) = std::sync::mpsc::channel();
    let (done, finish) = std::sync::mpsc::channel::<()>();
    let broker = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        asked.send(line).unwrap();
        let _ = finish.recv();
        drop(stream);
    });
    click(&mut app, place(&grid, "Try again", false));
    let line = heard.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(line.contains("\"name\":\"catch-up\""), "{line}");
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = screen(&app).text();
    assert!(text.contains("Go to Claude Code"), "{text}");
    assert!(!text.contains("Try again"), "{text}");
    let ends = model::load(dir.path())
        .into_iter()
        .filter(|l| l.kind == "catch_up_end")
        .count();
    assert_eq!(ends, 1, "only the first one ended");
    done.send(()).unwrap();
    broker.join().unwrap();
    let _ = fs::remove_file(&socket);
}

/// A catch-up running has Stop catching up under its tab's button: its agent is asked to
/// stop as its tab's × asks, and the card says it was stopped, with Try again, which starts a
/// new agent that's given the work.
#[test]
#[cfg(unix)]
fn a_running_catch_up_stops_from_its_card_and_try_again_starts_afresh() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    agent_says(&mut app, AgentState::Working, "Working");
    let grid = until(&mut app, "offered stop", |t| {
        t.contains("[Go to Claude Code]") && t.contains("[Stop catching up]")
    });
    let (x, y) = place(&grid, "[Stop catching up]", false);
    click(&mut app, (x + 1, y));
    let grid = screen(&app);
    if grid.text().contains("Cancel") {
        click(&mut app, on_row(&grid, "Cancel", "Stop"));
    }
    let grid = until(&mut app, "said it stopped", |t| {
        t.contains("The catch-up didn't") && t.contains("Try again")
    });
    assert!(grid.text().contains("tab was"), "{}", grid.text());
    assert!(app.member_index("catch-up").is_none());

    click(&mut app, place(&grid, "Try again", false));
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    until(&mut app, "runs again", |t| t.contains("Go to Claude Code"));
    let lines = model::load(dir.path());
    let starts = lines.iter().filter(|l| l.kind == "catch_up").count();
    let ends: Vec<&str> = lines
        .iter()
        .filter(|l| l.kind == "catch_up_end")
        .map(|l| l.title.as_str())
        .collect();
    assert_eq!((starts, ends), (2, vec!["stopped"]));
}

/// Cellix quit, or the workspace closed, while a catch-up's agent worked, and its host kept
/// it: the window that opens on the workspace again finds the agent's tab still running. The
/// card says it's catching up, not that it stopped, with nothing started twice, and once the
/// agent's turn is over it has finished with what it left.
#[test]
#[cfg(unix)]
fn a_catch_up_still_running_when_the_window_opens_again_is_followed_to_its_end() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    agent_says(&mut app, AgentState::Working, "Working");
    // A new window knows only the project's log and the tabs its hosts kept: what this one
    // knew of the run and of what the agent said is gone.
    app.catch_up = None;
    app.compass.running = None;
    app.team = crate::team_core::Team::default();
    app.team.quiet = Duration::from_millis(100);
    app.compass.read();
    let grid = until(&mut app, "followed it on", |t| {
        // Both words were already on the pre-reopen card. Wait for
        // the restored card before delivering the new agent event.
        t.contains("Go to Claude Code")
            && t.contains("Catching up")
            && t.contains("Send instructions now")
    });
    assert!(!grid.text().contains("Try again"), "{}", grid.text());
    agent_says(&mut app, AgentState::Idle, "Finished");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let said = app.message.borrow().clone();
        if said.contains("Claude Code finished catching up: 2 notes wait for you") {
            break;
        }
        assert!(Instant::now() < deadline, "never finished: {said}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let lines = model::load(dir.path());
    let starts = lines.iter().filter(|l| l.kind == "catch_up").count();
    let ends: Vec<&str> = lines
        .iter()
        .filter(|l| l.kind == "catch_up_end")
        .map(|l| l.title.as_str())
        .collect();
    assert_eq!((starts, ends), (1, vec!["finished"]));
}

/// A stand-in for the folder's broker, which runs the window's agents' team: it takes one
/// start for each of `answers`, says what it was asked on the receiver, and answers with that
/// line, or holds the start, as one still starting its agent does, till the test says.
#[cfg(unix)]
fn stand_in_broker(
    app: &mut App,
    answers: Vec<Option<String>>,
) -> (
    std::sync::mpsc::Receiver<String>,
    std::sync::mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    app.team.remote = true;
    let socket = cellix_agent::socket_path(app.workspace.root());
    let folder = socket.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
    let _ = fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let (asked, heard) = std::sync::mpsc::channel();
    let (done, finish) = std::sync::mpsc::channel::<()>();
    let broker = std::thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            asked.send(line).unwrap();
            match answer {
                Some(answer) => writeln!(stream, "{answer}").unwrap(),
                None => {
                    let _ = finish.recv();
                }
            }
        }
        let _ = fs::remove_file(&socket);
    });
    (heard, done, broker)
}

/// What the project's log says the catch-ups that ended ended with.
fn ends_why(root: &Path) -> Vec<String> {
    model::load(root)
        .into_iter()
        .filter(|l| l.kind == "catch_up_end")
        .map(|l| l.why)
        .collect()
}

/// A start that fails at once says why on the card, where it said "Claude Code ended before it
/// finished" whatever the reason, since the agent's tab wasn't there yet: the user's catch-up
/// ended 86 ms after it began, each time, the folder's broker unable to start anything (its
/// program taken away by an upgrade). Try again asks again, and says what went wrong then.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_start_fails_says_why_and_not_that_it_ended() {
    let (dir, mut app) = catch_up_project((160, 50));
    let gone = cellix_agent::team::Answer::fail(
        cellix_agent::team::code::FAILED,
        "could not start Claude Code: No such file or directory (os error 2)",
    );
    let away = cellix_agent::team::Answer::fail(
        cellix_agent::team::code::FAILED,
        "the folder's broker didn't answer: Connection refused (os error 61)",
    );
    let (heard, _done, broker) =
        stand_in_broker(&mut app, vec![Some(gone.line()), Some(away.line())]);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    heard.recv_timeout(Duration::from_secs(30)).unwrap();
    let grid = until(&mut app, "said it didn't finish", |t| {
        t.contains("Try again")
    });
    let text = grid.text();
    assert!(!text.contains("ended before"), "{text}");
    assert!(text.contains("couldn't start"), "{text}");
    assert_eq!(
        ends_why(dir.path()),
        ["Cellix couldn't start Claude Code: No such file or directory."]
    );

    click(&mut app, place(&grid, "Try again", false));
    heard.recv_timeout(Duration::from_secs(30)).unwrap();
    let grid = until(&mut app, "said why again", |t| {
        t.contains("Try again") && t.contains("didn't answer")
    });
    assert!(!grid.text().contains("ended before"), "{}", grid.text());
    let why = ends_why(dir.path());
    assert_eq!(why.len(), 2, "{why:?}");
    assert!(
        why[1].starts_with("Cellix's broker for this folder didn't answer"),
        "{why:?}"
    );
    broker.join().unwrap();
}

/// The folder's broker already has an agent called catch-up that this window doesn't show, so
/// it refuses the start under that name ("already called"), at once and on every Try again.
/// The catch-up asks again under a free name, and runs; the log knows it by that name, so a
/// window opened later still finds it.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_name_the_broker_has_starts_under_another() {
    let (dir, mut app) = catch_up_project((160, 50));
    let taken = cellix_agent::team::Answer::fail(
        cellix_agent::team::code::USAGE,
        "an agent here is already called catch-up: give another --name",
    );
    let (heard, done, broker) = stand_in_broker(&mut app, vec![Some(taken.line()), None]);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    let first = heard.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(first.contains("\"name\":\"catch-up\""), "{first}");
    let deadline = Instant::now() + Duration::from_secs(30);
    let second = loop {
        app.poll();
        if let Ok(line) = heard.try_recv() {
            break line;
        }
        assert!(Instant::now() < deadline, "{}", screen(&app).text());
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(second.contains("\"name\":\"catch-up-2\""), "{second}");
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = screen(&app).text();
    assert!(text.contains("Go to Claude Code"), "{text}");
    assert!(!text.contains("Try again"), "{text}");
    assert!(ends_why(dir.path()).is_empty());
    let runs = model::catch_ups(&model::load(dir.path()), &[]).runs;
    assert_eq!(runs.len(), 1, "one catch-up, asked twice: {runs:?}");
    assert_eq!(runs[0].member, "catch-up-2");
    done.send(()).unwrap();
    broker.join().unwrap();
}

/// A company's own build of Claude Code, whose hooks never reach Cellix (its managed settings
/// may turn plugins off): it says its version its own way, asks first whether to trust the
/// folder, and once answered waits at its prompt with Claude Code's hint under it. It says
/// when it's given the catch-up's work, and echoes anything else typed in.
#[cfg(unix)]
const SILENT_AGENT: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo 'claude 2.1.336.1884 (ASBX Claude Code, channel head)'
  exit 0
fi
printf 'Do you trust the files in this folder?\n> 1. Yes, proceed\n  2. No, exit\n'
IFS= read -r answer
[ "$answer" = 1 ] || exit 1
# Keep the kernel's echo of the long paste out of the agent's reply.
# The agent still prints each line it receives.
stty -echo || exit 1
printf '\033[2J\033[H'
printf 'Welcome to ASBX Claude Code\n\n> \n  ? for shortcuts\n'
while IFS= read -r line; do
  case "$line" in
    "Catch Compass up"*) printf 'given the work\n' ;;
    "") ;;
    *) printf 'got: %s\n' "$line" ;;
  esac
done
"#;

/// An agent that never says it's ready, through hooks that don't reach Cellix, was never
/// given the catch-up's work: its start waited a minute and answered that the work hadn't
/// gone in, and the card said it didn't finish, while the agent sat at its prompt. Now the
/// card says it's waiting to give it the work, with a button to give it now; nothing is typed
/// while the agent asks whether to trust the folder, since that would answer it; and once the
/// person has answered and the agent waits at its prompt, it's given the work.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_agent_never_says_its_ready_is_given_the_work_at_its_prompt() {
    let (_dir, mut app) = catch_up_project((160, 50));
    let agent = _dir.path().join("bin/claude");
    crate::test_program::write_program(&agent, SILENT_AGENT).unwrap();
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    // Its start's answer, as the team gives it after waiting the longest it waits.
    let (_, give) = app.catch_up.as_mut().expect("it runs").hold_start();
    agent_shows(&mut app, "Do you trust the files");
    let not_sent = cellix_agent::team::Answer::ok(serde_json::json!({
        "name": "catch-up", "kind": "claude", "started": true, "task_sent": false
    }));
    give.send(not_sent.line()).unwrap();
    let grid = until(&mut app, "said it waits", |t| {
        t.contains("Send instructions now")
    });
    let text = grid.text();
    assert!(text.contains("Claude Code isn't ready"), "{text}");
    assert!(!text.contains("Try again"), "{text}");
    // While it asks, nothing is typed: that would answer it.
    // Longer than a screen that stays the same is waited on before it's taken as a prompt.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !agent_screen(&app).contains("got"),
        "{}",
        agent_screen(&app)
    );
    assert!(app.catch_up.as_ref().is_some_and(|r| !r.work_sent()));

    // The person answers it in its tab; it waits at its prompt, and is given the work.
    let index = app.member_index("catch-up").unwrap();
    app.dock.sessions[index].send_line("1").unwrap();
    agent_shows(&mut app, "given the work");
    agent_shows(&mut app, "got: Your notes wait for the person's yes");
    until(&mut app, "said it's reading", |t| {
        t.contains("Claude Code is reading") && !t.contains("Send instructions")
    });
    assert!(app.catch_up.as_ref().is_some_and(|r| r.work_sent()));
}

/// Until the start's answer comes, the card says the agent is starting, not reading: an
/// unanswered start means the work may not have reached it, which reading would deny.
#[test]
#[cfg(unix)]
fn a_card_says_starting_until_the_start_answers() {
    let (_dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    // Its start's answer is held, as a folder's broker's comes on a thread of its own.
    let (_held, keep) = app.catch_up.as_mut().expect("it runs").hold_start();
    agent_shows(&mut app, "stand-in up");
    let grid = until(&mut app, "said it's starting", |t| {
        t.contains("Claude Code is starting")
    });
    assert!(!grid.text().contains("is reading"), "{}", grid.text());
    drop(keep);
}

/// A catch-up whose start says the work went in, as a folder's broker answers for a start
/// it made apart from the window: the agent's tab joins the window a moment later, and until
/// it has had that moment, no tab here doesn't end it. Only once the moment has passed
/// without the tab does the card say it ended before it finished.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_tab_is_still_joining_isnt_ended_by_its_starts_word() {
    let (_dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    // The start's answer says the work went in, while its tab, which the folder's broker
    // starts apart from the window, hasn't joined here yet.
    let (_, give) = app.catch_up.as_mut().expect("it runs").hold_start();
    let sent = cellix_agent::team::Answer::ok(serde_json::json!({
        "name": "catch-up", "kind": "claude", "started": true, "task_sent": true
    }));
    give.send(sent.line()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.catch_up.as_ref().is_some_and(|run| run.work_sent()) {
        assert!(
            Instant::now() < deadline,
            "its start never said the work went in"
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    // Its tab isn't in this window yet, as it's still joining: nothing ends it.
    app.dock.sessions.clear();
    let grid = until(&mut app, "said it runs", |t| {
        t.contains("Go to Claude Code")
    });
    let text = grid.text();
    assert!(text.contains("is reading"), "{text}");
    assert!(!text.contains("Try again"), "{text}");
    // Once the moment has passed without the tab joining, it ended before it finished, and
    // the card says so with Try again.
    std::thread::sleep(Duration::from_secs(6));
    let grid = until(&mut app, "said it didn't finish", |t| {
        t.contains("Try again")
    });
    let text = grid.text();
    assert!(
        text.contains("ended before") && text.contains("it finished"),
        "the card says it ended before it finished:\n{text}"
    );
}

/// A start whose answer never comes, as when its request went to a broker that went away,
/// is given its work by the person, never on a guess: where the work went in with the start
/// itself, the start may have happened and the agent may have it already, and sending the
/// whole of it again on a guess would run it twice. The card says so with the button.
#[test]
#[cfg(unix)]
fn a_catch_up_whose_start_never_answers_offers_the_button_and_never_sends_on_a_guess() {
    let (_dir, mut app) = catch_up_project((160, 50));
    app.clock = crate::clock::Clock::stopped();
    // Time before Start cannot count toward the start timeout.
    app.clock
        .advance(Duration::from_secs(cellix_agent::team::READY_MOST + 1));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    // The start is asked, and never answers: the sender is kept alive, so the answer isn't
    // disconnected either.
    let (_held, keep) = app.catch_up.as_mut().expect("it runs").hold_start();
    agent_shows(&mut app, "stand-in up");
    // The work went in with the start itself: the stand-in has written its notes from its
    // first argument, with nothing typed in.
    agent_shows(&mut app, "noted two");
    app.clock
        .advance(Duration::from_secs(cellix_agent::team::READY_MOST));
    app.poll();
    assert!(
        !screen(&app).text().contains("Send instructions now"),
        "still waiting at the deadline"
    );
    let screen = agent_screen(&app);
    assert!(!screen.contains("got:"), "nothing was typed:\n{screen}");
    // Once the longest a start may take has passed, the card offers the button, and says the
    // work may not have reached it.
    app.clock.advance(Duration::from_secs(1));
    let grid = until(&mut app, "offered the button", |t| {
        t.contains("Send instructions now")
    });
    let text = grid.text();
    assert!(
        text.contains("may not have") && text.contains("its instructions"),
        "the card says the work may not have reached it:
{text}"
    );
    // It isn't sent on a guess: the agent still has only what its start carried.
    std::thread::sleep(Duration::from_millis(150));
    app.poll();
    assert!(!app.catch_up.as_ref().is_some_and(|r| r.work_sent()));
    let screen = agent_screen(&app);
    assert!(!screen.contains("got:"), "nothing was typed:\n{screen}");
    // The person sends it: the whole prompt is typed in, and the stand-in notes it again.
    // Pressed where the button is now: the polls since the card was read can move it (a
    // notice joins the foot), and a press on where it was went elsewhere.
    let grid = until(&mut app, "still offered the button", |t| {
        t.contains("Send instructions now")
    });
    let (x, y) = place(&grid, "[Send instructions now]", false);
    click(&mut app, (x, y));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.catch_up.as_ref().is_some_and(|r| r.work_sent()) {
        assert!(Instant::now() < deadline, "the button never sent it");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    // The whole prompt was typed in, and the stand-in wrote its notes again: the screen
    // holds both its first word's echo and a second "noted two".
    // Delivery can be acknowledged before the child writes and the PTY renders
    // its output. Wait for the second observation within the same deadline.
    loop {
        app.poll();
        let screen = agent_screen(&app);
        if screen.matches("noted two").count() >= 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "missing second note report:\n{screen}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(keep);
}

/// A company's `claude` can be a script that runs the agent as its child without handing it
/// its own process: the agent's hooks then name the child, not the program Cellix started,
/// and their word was taken for another agent's, so it was never heard to be ready. A word
/// from the program's own child is its word; from one its child ran, with a shell between,
/// it isn't.
#[test]
#[cfg(unix)]
fn an_agent_run_by_a_wrapper_is_heard_through_its_hooks() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((160, 50));
    let bin = dir.path().join("bin");
    crate::test_program::write_program(
        &bin.join("real-agent"),
        "#!/bin/sh\nprintf 'agent pid %s\\n' $$\nexec cat\n",
    )
    .unwrap();
    // Not `exec`: the wrapper waits on the agent, as a script that sets things up after.
    let wrapper = bin.join("claude");
    crate::test_program::write_program(
        &wrapper,
        format!(
            "#!/bin/sh\n{} \"$@\"\necho wrapper done\n",
            bin.join("real-agent").display()
        ),
    )
    .unwrap();
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "agent pid");
    let screen_text = agent_screen(&app);
    let child: u32 = screen_text
        .split("agent pid ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|pid| pid.parse().ok())
        .expect("its pid");
    let index = app.member_index("catch-up").unwrap();
    assert_ne!(app.dock.sessions[index].program_pid(), Some(child));
    let says = |app: &mut App, pid: u32| {
        app.serve(cellix_agent::Request::Agent(cellix_agent::AgentEvent {
            session: "s-catch-up".into(),
            agent: "Claude Code".into(),
            state: AgentState::Idle,
            detail: "Ready".into(),
            folder: String::new(),
            pid: Some(pid),
            transcript: String::new(),
            name: "catch-up".into(),
            prompt: String::new(),
            by: None,
        }));
    };
    // A process the agent didn't start isn't it.
    says(&mut app, 1);
    assert_eq!(app.doing(index), crate::team_core::Doing::Starting);
    says(&mut app, child);
    assert!(
        matches!(app.doing(index), crate::team_core::Doing::Done(_)),
        "{:?}",
        app.doing(index)
    );
}

/// A catch-up whose tab the person closes says it was stopped, plainly, with what it kept and
/// Try again; Try again starts another, and one whose agent ends early says so.
#[test]
#[cfg(unix)]
fn a_catch_up_that_stops_says_so_and_offers_try_again() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((160, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "stand-in up");
    agent_says(&mut app, AgentState::Idle, "Ready");
    agent_shows(&mut app, "noted two");
    let index = app.member_index("catch-up").unwrap();
    app.dock.close(index);
    app.compass.read();
    let grid = until(&mut app, "said it stopped", |t| {
        t.contains("The catch-up didn't") && t.contains("kept")
    });
    let text = grid.text();
    for words in ["tab was", "2 notes were kept.", "Try again"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }

    click(&mut app, place(&grid, "Try again", false));
    agent_shows(&mut app, "stand-in up");
    let index = app.member_index("catch-up").unwrap();
    app.dock.sessions[index].stop();
    let grid = until(&mut app, "said it failed", |t| {
        t.contains("Claude Code ended before")
    });
    assert!(grid.text().contains("Try again"), "{}", grid.text());
    let ends: Vec<String> = model::load(dir.path())
        .into_iter()
        .filter(|l| l.kind == "catch_up_end")
        .map(|l| l.title)
        .collect();
    assert_eq!(ends, ["stopped", "failed"]);
}

/// The catch-up's notes, reviewed: the sidebar's one card for them opens Decisions with only
/// them, oldest first, each with Yes and No; one answered leaves the list at once. Record all
/// asks once and records the rest; Dismiss all asks too, and sets them aside.
#[test]
fn the_catch_ups_notes_are_reviewed_one_by_one_or_all_at_once() {
    let dir = project();
    let root = dir.path();
    let run = model::start_catch_up(root, "Claude Code", "catch-up").unwrap();
    let day = |days_ago: u64| (now_secs() - days_ago * DAY_SECS) * 1000;
    let mut ids = Vec::new();
    for (title, days_ago, from) in [
        ("Search waits until sync is done", 18, "docs/PLAN.md:3"),
        ("Dropped the CRDT approach", 12, "abc1234"),
        ("Offline first before sharing", 6, "def5678"),
    ] {
        let id = model::note(
            root,
            NoteKind::Change,
            NewNote {
                title: title.into(),
                why: "It came up in review".into(),
                by: "Claude Code".into(),
                at: Some(day(days_ago)),
                from: Some(from.into()),
                catch_up: Some(run.clone()),
                ..NewNote::default()
            },
        )
        .unwrap();
        ids.push(id);
    }
    model::end_catch_up(root, &run, model::CatchUpEnd::Finished, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (170, 50));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "showed the review card", |t| {
        t.contains("3 notes wait for")
    });
    // One card for the three, not one each.
    assert!(!grid.text().contains("Yes, record it"), "{}", grid.text());
    click(&mut app, place(&grid, "Review them", false));
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "FROM THE CATCH-UP",
        "Claude Code read the history on",
        "Record all 3",
        "Dismiss all",
        "Show every decision",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Oldest first, and only the catch-up's: not the decision file's.
    let (_, first) = place(&grid, "Search waits until sync is done.", false);
    let (_, last) = place(&grid, "Offline first before sharing.", false);
    assert!(first < last);
    assert!(!text.contains("Decided: Use SQLite."), "{text}");
    // Where it was found is in the evidence of the first, picked.
    let (x, y) = place(&grid, "More detail: where this comes from", false);
    click(&mut app, (x + 2, y));
    let text = screen(&app).text();
    assert!(text.contains("Found in"), "{text}");
    assert!(text.contains("docs/PLAN.md:3"), "{text}");

    // Yes on one row: it leaves the list at once, and is on the record.
    let grid = screen(&app);
    let (_, row) = place(&grid, "Dropped the CRDT approach.", false);
    let row_text = grid.row_text(row);
    let yes = row_text.rfind("Yes").unwrap();
    click(&mut app, (row_text[..yes].chars().count() as u16 + 1, row));
    let grid = screen(&app);
    assert!(
        !grid.text().contains("Dropped the CRDT approach."),
        "{}",
        grid.text()
    );
    assert!(grid.text().contains("Record all 2"), "{}", grid.text());
    assert!(
        model::notes(root)
            .iter()
            .any(|n| n.id == ids[1] && n.confirmed)
    );

    // Record all asks first; Cancel leaves everything as it was.
    click(&mut app, place(&grid, "Record all 2", false));
    let grid = screen(&app);
    assert!(
        grid.text().contains("Record all 2 notes?"),
        "{}",
        grid.text()
    );
    click(&mut app, place(&grid, "Cancel", false));
    let grid = screen(&app);
    assert!(!grid.text().contains("Record all 2 notes?"));
    click(&mut app, place(&grid, "Record all 2", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Yes, record all", false));
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        text.contains("Every note from the catch-up is answered"),
        "{text}"
    );
    assert!(!foot(&grid).contains("need"), "{}", foot(&grid));
    assert!(
        model::notes(root).iter().all(|n| n.confirmed),
        "{:?}",
        model::notes(root)
    );
    // The next read says the same: nothing of the catch-up waits.
    app.compass.read();
    until(&mut app, "read the answers", |t| {
        t.contains("Every note from the catch-up is answered") && !t.contains("wait for you")
    });

    // Dismiss all, on another catch-up's note, asks too and sets it aside.
    let again = model::start_catch_up(root, "Claude Code", "catch-up").unwrap();
    let extra = model::note(
        root,
        NoteKind::Paused,
        NewNote {
            title: "Paused the export".into(),
            by: "Claude Code".into(),
            at: Some(day(3)),
            catch_up: Some(again.clone()),
            ..NewNote::default()
        },
    )
    .unwrap();
    model::end_catch_up(root, &again, model::CatchUpEnd::Finished, "").unwrap();
    app.compass.read();
    let grid = until(&mut app, "showed the next", |t| {
        t.contains("1 note waits for")
    });
    click(&mut app, place(&grid, "Review them", true));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Dismiss all", false));
    let grid = screen(&app);
    assert!(grid.text().contains("Dismiss the note?"), "{}", grid.text());
    click(&mut app, place(&grid, "Yes, dismiss all", false));
    assert!(model::notes(root).iter().all(|n| n.id != extra));
}

/// All projects offers each workspace Compass doesn't track at its foot, and Track it tracks
/// it from there.
#[test]
fn an_untracked_workspace_is_tracked_from_all_projects() {
    let (_dir, mut spaces) = tracked_window((170, 50));
    let other = tempfile::tempdir().unwrap();
    spaces.open(other.path().to_path_buf());
    spaces.switch(0);
    spaces.app_mut().run(Command::CompassAllProjects);
    spaces.poll();
    let name = other
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let said = format!("{name} isn't tracked.");
    let grid = window_screen(&spaces);
    assert!(
        grid.text()
            .contains("1 project tracked · 1 workspace isn't"),
        "{}",
        grid.text()
    );
    let (_, y) = place(&grid, &said, false);
    let row = grid.row_text(y);
    let x = row[..row.find("Track it").expect("Track it")]
        .chars()
        .count() as u16;
    press(&mut spaces, (x + 1, y));
    assert!(spaces.app().compass().tracked(other.path()).is_some());
    assert!(spaces.layer.is_some(), "the layer stays");
    let grid = window_screen(&spaces);
    assert!(!grid.text().contains(&said), "{}", grid.text());
}

/// A project with no history Compass reads (no commits, releases or progress) and `n`
/// decisions a finished catch-up left waiting, a day apart: "Note 01" the oldest. Its titles
/// are long, so a row cuts them short and the detail has them whole.
fn many_decisions(n: usize) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"], now_secs());
    let run = model::start_catch_up(root, "Claude Code", "catch-up").unwrap();
    for i in 1..=n {
        let days_ago = (n + 1 - i) as u64;
        model::note(
            root,
            NoteKind::Decision,
            NewNote {
                title: format!(
                    "Note {i:02} members will sign in through each brand's own Ory instance, \
                     not one login shared by every brand"
                ),
                why: "Each brand keeps its own customers".into(),
                by: "Claude Code".into(),
                at: Some((now_secs() - days_ago * DAY_SECS) * 1000),
                catch_up: Some(run.clone()),
                ..NewNote::default()
            },
        )
        .unwrap();
    }
    model::end_catch_up(root, &run, model::CatchUpEnd::Finished, "").unwrap();
    dir
}

/// The wheel turned down over `(x, y)` a notch at a time until `words` are on the page's
/// sheet, as a person scrolls to a row: it's then at the sheet's foot.
fn wheel_to(app: &mut App, (x, y): (u16, u16), words: &str) -> Grid {
    for _ in 0..100 {
        let grid = screen(app);
        if in_the_sheet(app, &grid, words) {
            return grid;
        }
        app.handle(Event::Mouse(MouseEvent {
            kind: MouseKind::ScrollDown,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
    panic!(
        "{words:?} never scrolled into view:\n{}",
        screen(app).text()
    );
}

/// The rows past the Compass page's sheet with a card's panel painted on them: the bar at the
/// foot, which a card opened under a long list was drawn over.
fn cards_past_the_sheet(app: &App, grid: &Grid) -> Vec<u16> {
    let popup = app.view.theme.popup;
    let card = |paint: &cellix_render::Paint| matches!(paint, cellix_render::Paint::Panel { fill: Some(fill), .. } if *fill == popup);
    (app.sheet_area().bottom()..grid.height())
        .filter(|y| grid.paint_on_row(*y).any(card))
        .collect()
}

/// Whether `words` are on a row of the Compass page's sheet, not past its foot.
fn in_the_sheet(app: &App, grid: &Grid, words: &str) -> bool {
    let sheet = app.sheet_area();
    (sheet.y..sheet.bottom()).any(|y| grid.row_text(y).contains(words))
}

/// The project's Decisions page, opened from the sidebar's This project once the catch-up's
/// notes are read.
fn decisions_page(app: &mut App) -> Grid {
    app.run(Command::CompassTrack);
    let grid = until(app, "read the notes", |t| t.contains("notes wait for"));
    let (x, y) = place(&grid, "Decisions", true);
    click(app, (x + 1, y));
    until(app, "opened Decisions", |t| t.contains("NOT CONFIRMED"))
}

/// In a short, narrow window, the last of 21 decisions pressed opens its detail under its row,
/// and the page scrolls to show it: the detail's words are on the sheet, and nothing of its
/// panel is drawn past the sheet's foot onto the bar, where a detail opened under the whole
/// list ran (the report on 0.25.3). The map's mark and its evidence do the same.
#[test]
fn a_decision_opened_near_the_foot_is_scrolled_into_view_and_kept_on_the_sheet() {
    let dir = many_decisions(21);
    let mut app = App::new(dir.path().to_path_buf(), (100, 30));
    decisions_page(&mut app);
    let sheet = app.sheet_area();
    let middle = (sheet.x + sheet.w / 2, sheet.y + sheet.h / 2);
    let grid = wheel_to(&mut app, middle, "note 01");
    let (x, y) = place(&grid, "note 01", true);
    click(&mut app, (x + 1, y));
    let grid = screen(&app);
    let text = grid.text();
    assert_eq!(
        cards_past_the_sheet(&app, &grid),
        Vec::<u16>::new(),
        "a card's panel past the sheet:\n{text}"
    );
    // The row pressed and the whole of its detail are in view.
    for words in [
        "note 01",
        "Each brand keeps its own customers.",
        "Not on the record until you say yes.",
        "More detail: where this comes from",
    ] {
        assert!(
            in_the_sheet(&app, &grid, words),
            "{words:?} not in view:\n{text}"
        );
    }
    // Opened under its row: its line follows the row pressed.
    let (_, row) = place(&grid, "note 01", false);
    let (_, why) = place(&grid, "Each brand keeps its own customers.", false);
    assert!(row < why && why - row <= 8, "{text}");

    // The map: a mark pressed shows its detail, scrolled into view and kept on the sheet.
    let (x, y) = place(&grid, "Map", false);
    click(&mut app, (x + 1, y));
    let grid = screen(&app);
    // The page's own columns of a row, past the sidebar.
    let page_row = |grid: &Grid, y: u16| -> String {
        grid.row_text(y)
            .chars()
            .skip(usize::from(sheet.x))
            .collect()
    };
    let lane = (sheet.y..sheet.bottom())
        .find(|y| {
            let row = page_row(&grid, *y);
            row.trim_start().starts_with("Decisions") && row.contains(['○', '●'])
        })
        .unwrap_or_else(|| panic!("no decisions lane:\n{}", grid.text()));
    let row = page_row(&grid, lane);
    let at = row.find(['○', '●']).unwrap();
    click(&mut app, (sheet.x + row[..at].chars().count() as u16, lane));
    let grid = screen(&app);
    let text = grid.text();
    assert_eq!(
        cards_past_the_sheet(&app, &grid),
        Vec::<u16>::new(),
        "{text}"
    );
    assert!(
        in_the_sheet(&app, &grid, "More detail: where this comes from"),
        "{text}"
    );
    // Its evidence opened is scrolled into view too.
    let (x, y) = place(&grid, "More detail: where this comes from", false);
    click(&mut app, (x + 2, y));
    let grid = screen(&app);
    assert!(in_the_sheet(&app, &grid, "Written by"), "{}", grid.text());
    assert_eq!(cards_past_the_sheet(&app, &grid), Vec::<u16>::new());
}

/// On a wide page the detail stands beside the list, and while the list is scrolled it stays
/// beside the rows in view: the last of 40 pressed shows its detail at once, where it stood
/// level with the list's top, scrolled out of sight.
#[test]
fn a_decisions_detail_beside_the_list_stays_beside_the_rows_in_view() {
    let dir = many_decisions(40);
    let mut app = App::new(dir.path().to_path_buf(), (190, 30));
    decisions_page(&mut app);
    let sheet = app.sheet_area();
    let middle = (sheet.x + sheet.w / 3, sheet.y + sheet.h / 2);
    let grid = wheel_to(&mut app, middle, "note 01");
    let (x, y) = place(&grid, "note 01", true);
    click(&mut app, (x + 1, y));
    let grid = screen(&app);
    let text = grid.text();
    // The row stays where it was pressed, and its detail is beside it.
    assert!(grid.row_text(y).contains("note 01"), "{text}");
    assert_eq!(grid.cell(x, y).style.bg, app.view.theme.tint);
    let (body, line) = place(&grid, "Each brand keeps its own customers.", false);
    assert_eq!(grid.cell(body - 1, line).style.bg, app.view.theme.popup);

    for words in [
        "Each brand keeps its own customers.",
        "Not on the record until you say yes.",
        "More detail: where this comes from",
    ] {
        assert!(
            in_the_sheet(&app, &grid, words),
            "{words:?} not in view:\n{text}"
        );
    }
    let (detail_x, _) = place(&grid, "Each brand keeps its own customers.", false);
    assert!(detail_x > x + 40, "{text}");
    assert_eq!(
        cards_past_the_sheet(&app, &grid),
        Vec::<u16>::new(),
        "{text}"
    );
}

/// Where a project with nothing Compass reads but a catch-up's notes stands says what waits
/// for the person, on its page and in the sidebar, where it said "Nothing recorded yet." over
/// the notes listed under it (the report on 0.25.3); once they're all recorded, the latest.
#[test]
fn where_a_project_of_notes_alone_stands_says_what_waits_for_you() {
    let dir = many_decisions(3);
    let mut app = App::new(dir.path().to_path_buf(), (170, 40));
    let grid = decisions_page(&mut app);
    let text = grid.text();
    assert!(!text.contains("Nothing recorded yet."), "{text}");
    assert!(
        text.contains("3 decisions and changes from the catch-up wait for your yes."),
        "{text}"
    );
    // The sidebar's says it too, wrapped to its width.
    let sidebar = |y: u16| -> String {
        grid.row_text(y)
            .chars()
            .take(usize::from(app.sheet_area().x))
            .collect()
    };
    assert!(
        (0..grid.height()).any(|y| sidebar(y).contains("3 decisions and changes")),
        "{text}"
    );

    // Recorded, it's the latest of them.
    click(&mut app, place(&grid, "Review them", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Record all 3", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Yes, record all", false));
    let text = screen(&app).text();
    assert!(
        text.contains(
            "Decided: note 03 members will sign in through each brand's own Ory instance, not \
             one login shared by every brand."
        ),
        "{text}"
    );
    assert!(!text.contains("wait for your yes"), "{text}");
    assert!(!text.contains("Nothing recorded yet."), "{text}");
}

#[test]
fn compass_brief_links_evidence_and_selects_reviewable_work() {
    use crate::compass_view::{BriefAction, Hit};
    use cellix_input::{Key, KeyEvent};
    let dir = project();
    agent_note(dir.path(), "Review the proposed sync policy");
    let proposal =
        crate::harness::preview("Ship offline sync", &["engineering"], &[], None).unwrap();
    crate::harness::save(dir.path(), &proposal).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (180, 70));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "showed recommendations", |t| {
        t.contains("Select all")
    });
    for words in [
        "Project brief",
        "Ship offline sync",
        "Findings",
        "Recommendations",
        "Checked",
        "Give to",
    ] {
        assert!(grid.text().contains(words), "{words:?}:\n{}", grid.text());
    }
    click(&mut app, place(&grid, "Select all", true));
    let grid = screen(&app);
    let selected = app.compass_page.as_ref().unwrap().brief.selected.len();
    assert!(selected >= 1, "{}", grid.text());
    assert!(grid.text().contains(&format!("Add as to-dos ({selected})")));
    assert!(cellix_review::todos::list(dir.path()).is_empty());

    let contract_action = app
        .compass_page
        .as_ref()
        .unwrap()
        .brief
        .selected
        .values()
        .find(|rec| rec.title == "Define a measurable outcome")
        .unwrap();
    let (rect, _) = app
        .compass_page_spots()
        .0
        .into_iter()
        .find(|(_, hit)| hit == &Hit::BriefExpand(contract_action.id.clone()))
        .unwrap();
    assert!(grid.row_text(rect.y).contains("More"));
    click(&mut app, (rect.x + 1, rect.y));
    let grid = screen(&app);
    assert!(
        grid.text().contains("Acceptance criteria"),
        "{}",
        grid.text()
    );
    // An expanded contract cites its file; the findings' own sources wait behind their
    // Sources button. A file link must not trap Tab before later actions.
    let hits = app.compass_page_spots().0;
    let contract = Hit::BriefEvidence(crate::harness::FILE_NAME.to_string());
    assert!(
        hits.iter().filter(|(_, h)| h == &contract).count() >= 1,
        "{hits:?}"
    );
    assert!(
        hits.iter()
            .any(|(_, h)| matches!(h, Hit::BriefExpand(key) if key.starts_with("finding:"))),
        "{hits:?}"
    );
    let target = hits
        .iter()
        .rev()
        .find_map(|(_, h)| match h {
            Hit::BriefAction(_, BriefAction::Discuss) => Some(h.clone()),
            _ => None,
        })
        .unwrap();
    for _ in 0..=hits.len() {
        app.handle(Event::Key(KeyEvent::plain(Key::Tab)));
        if app.compass_page.as_ref().unwrap().brief.focus.as_ref() == Some(&target) {
            break;
        }
    }
    assert_eq!(
        app.compass_page.as_ref().unwrap().brief.focus.as_ref(),
        Some(&target)
    );
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    let draft = app
        .dock
        .draft
        .as_ref()
        .expect("Discuss opened a comment draft");
    assert!(draft.selection.starts_with("Compass recommendation "));
    assert!(!draft.ask);
    assert!(cellix_review::todos::list(dir.path()).is_empty());

    app.dock.draft = None;
    app.dock.open = false;
    let grid = screen(&app);
    click(&mut app, place(&grid, "harness.json", true));
    assert!(
        app.editors[app.active()]
            .buffer
            .path()
            .unwrap()
            .ends_with(crate::harness::FILE_NAME)
    );
}

/// A recommendation is a row of a list: a box that picks it for the bar above, its words,
/// one main button and More. More holds the rest, each saying what it does: Not now hides
/// it for a week, Not useful until its evidence changes. With the sidebar showing this
/// project beside the Brief, the Brief doesn't say again what its cards say: the note
/// waiting for a yes, the catch-up offer. Hidden, the Brief has them.
#[test]
fn a_recommendation_row_is_a_box_one_button_and_more() {
    let dir = project();
    agent_note(dir.path(), "Review the proposed sync policy");
    let proposal =
        crate::harness::preview("Ship offline sync", &["engineering"], &[], None).unwrap();
    crate::harness::save(dir.path(), &proposal).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (180, 70));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "showed recommendations", |t| {
        t.contains("Define a measurable outcome")
    });
    let text = grid.text();
    // The sidebar's card answers the note and offers the catch-up; the Brief beside it
    // says neither again.
    assert!(text.contains("Yes, record it"), "{text}");
    assert!(text.contains("Catch up on this"), "{text}");
    assert!(!text.contains("Review the project note"), "{text}");
    assert!(!text.contains("Catch up with an agent"), "{text}");
    for gone in [
        "Defer",
        "Ignore",
        "View evidence",
        "Hide details",
        "✓ Selected",
    ] {
        assert!(!text.contains(gone), "{gone:?} on a row:\n{text}");
    }
    // Its box, before its title; its one button and More under its words.
    let (title_x, title_y) = place(&grid, "Define a measurable outcome", false);
    let row = grid.row_text(title_y);
    let before: String = row.chars().take(title_x as usize).collect();
    assert!(before.trim_end().ends_with('☐'), "no box: {row}");
    let root = app.compass_page.as_ref().unwrap().project.clone().unwrap();
    let rec = app.compass.briefs[&root]
        .recommendations
        .iter()
        .find(|r| r.title == "Define a measurable outcome")
        .unwrap()
        .clone();
    let spots = app.compass_page_spots().0;
    let at = |hit: &crate::compass_view::Hit| {
        spots
            .iter()
            .find(|(_, h)| h == hit)
            .map(|(rect, _)| *rect)
            .unwrap_or_else(|| panic!("no {hit:?}"))
    };
    let request = at(&crate::compass_view::Hit::BriefGive(rec.id.clone()));
    let more = at(&crate::compass_view::Hit::BriefExpand(rec.id.clone()));
    assert_eq!(request.y, more.y, "one button and More on one row");
    let buttons = grid.row_text(more.y);
    assert!(
        buttons.contains("Give to") && buttons.contains("More"),
        "{buttons}"
    );
    // The box picks it.
    let pick = at(&crate::compass_view::Hit::BriefSelect(rec.id.clone()));
    click(&mut app, (pick.x, pick.y));
    let grid = screen(&app);
    assert!(grid.text().contains("Add as to-dos (1)"), "{}", grid.text());
    assert!(
        grid.row_text(pick.y).contains('☑'),
        "{}",
        grid.row_text(pick.y)
    );
    click(&mut app, (pick.x, pick.y));
    // More holds the rest, and says how Not now and Not useful differ.
    click(&mut app, (more.x + 1, more.y));
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Less",
        "Add as a to-do",
        "Not now",
        "Not useful",
        "Discuss",
        "Acceptance criteria",
    ] {
        assert!(text.contains(words), "{words:?}:\n{text}");
    }
    assert!(text.contains("hides it for 7 days"), "{text}");
    assert!(text.contains("hides it until its"), "{text}");
    let spots = app.compass_page_spots().0;
    let (later, _) = spots
        .iter()
        .find(|(_, h)| {
            h == &crate::compass_view::Hit::BriefAction(
                rec.id.clone(),
                crate::compass_view::BriefAction::Defer,
            )
        })
        .expect("its Not now");
    assert!(grid.row_text(later.y).contains("Not now"));
    // What Not now does to the journal is `brief_actions`' to test: tests here keep what's
    // tracked to themselves, and the journal's writer reads the person's own tracking.

    // With the sidebar put away, the Brief has what its cards said.
    app.run(Command::ToggleSidebar);
    let grid = until(&mut app, "showed the note's recommendation", |t| {
        t.contains("Review the project note")
    });
    assert!(
        grid.text().contains("Catch up with an agent"),
        "{}",
        grid.text()
    );
}

#[test]
fn compass_brief_refreshes_narrow_project_without_launching_an_agent() {
    use cellix_input::{Key, KeyEvent};
    // Narrow, and tall enough that the recommendation naming the new note shows under the
    // Brief's harness line.
    let dir = project();
    let mut app = App::new(dir.path().to_path_buf(), (92, 44));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "read the brief", |t| {
        t.contains("Checked") && t.contains("Findings")
    });
    assert!(grid.text().contains("Refresh"));
    agent_note(dir.path(), "Use a bounded retry delay");
    app.handle(Event::Key(KeyEvent::plain(Key::Char('r'))));
    assert!(!app.compass.fresh);
    until(&mut app, "refreshed the recorded evidence", |t| {
        t.to_lowercase().contains("bounded retry")
    });
    assert!(app.compass.running.is_none());
    assert!(cellix_review::todos::list(dir.path()).is_empty());
}

#[test]
fn compass_brief_opens_requested_work_in_the_native_todo_editor() {
    use cellix_review::todos;
    let dir = project();
    agent_note(dir.path(), "Review the proposed sync policy");
    let mut app = App::new(dir.path().to_path_buf(), (170, 54));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    // The note's recommendation is the sidebar's card's to answer while it's beside the
    // Brief: put away, the Brief has it.
    app.run(Command::ToggleSidebar);
    let grid = until(&mut app, "showed recommendations", |t| {
        t.contains("Give to")
    });
    let root = app.compass_page.as_ref().unwrap().project.clone().unwrap();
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
    let super::Overlay::TodoForm(form) = &app.view.overlay else {
        panic!("no native To-do editor:\n{}", screen(&app).text());
    };
    assert_eq!(form.id.as_deref(), Some(id.as_str()));
    assert_eq!(form.opened_title, rec.title);
    assert_eq!(todos::list(&root).len(), 1);
}

/// Setting up a harness lives in the Agents tab: Compass's sidebar no longer offers it, and
/// the Brief says only that there is none, with Set up, which sets up this workspace's
/// harness, before tracking and after.
#[test]
fn compass_brief_offers_a_harness_for_the_selected_workspace_before_and_after_tracking() {
    let dir = project();
    let nested = dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    let nested = dunce::canonicalize(nested).unwrap();
    let mut app = App::new(nested.clone(), (130, 50));
    app.run(Command::ShowCompass);
    let set_up = |app: &mut App, grid: &Grid| {
        assert!(!grid.text().contains("Adopt harness"), "{}", grid.text());
        assert!(grid.text().contains("No harness yet"), "{}", grid.text());
        click(app, on_row(grid, "No harness yet", "Set up"));
        assert_eq!(
            app.workspace_request.take(),
            Some(super::WorkspaceRequest::AdoptHarness(nested.clone()))
        );
    };
    let grid = screen(&app);
    click(&mut app, place(&grid, "Preview project brief", false));
    let grid = until(&mut app, "previewed the Brief", |t| {
        t.contains("No harness yet")
    });
    set_up(&mut app, &grid);
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "tracked the repository", |text| {
        text.contains("THIS PROJECT")
    });
    assert!(!grid.text().contains("Adopt harness"), "{}", grid.text());
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).trim_start().starts_with("Brief"))
        .expect("the sidebar's Brief");
    let x = grid.row_text(y).find("Brief").unwrap() as u16;
    click(&mut app, (x, y));
    let grid = until(&mut app, "opened the Brief", |t| {
        t.contains("No harness yet")
    });
    set_up(&mut app, &grid);
    assert!(!dir.path().join(crate::harness::FILE_NAME).exists());
    assert!(!nested.join(crate::harness::FILE_NAME).exists());
}

#[test]
fn compass_distinguishes_the_seed_mean_from_individual_and_best_runs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    for (seed, score) in [(1, 0.31), (2, 0.21)] {
        let path = root.join(format!("runs/decoder-{seed}"));
        fs::create_dir_all(&path).unwrap();
        let data = serde_json::json!({
            "method":"Decoder", "status":"done", "role":"candidate",
            "dataset":"Books", "evaluation_protocol":"test","seed":seed,
            "finished":1764590400+seed,"primary_metric":"recall","metrics":{"recall":score}
        });
        fs::write(path.join("results.json"), data.to_string()).unwrap();
    }
    let references = serde_json::json!([{"name":"Encoder","source":"Table 2","dataset":"Books",
        "evaluation_protocol":"test","metrics":{"recall":0.28}}]);
    fs::write(root.join("runs/reference.json"), references.to_string()).unwrap();
    let mut app = App::new(root, (166, 70));
    app.run(Command::ShowCompass);
    let grid = until(&mut app, "preview a study", |s| s.contains("It's research"));
    click(&mut app, place(&grid, "It's research", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Preview project brief", false));
    let grid = until(&mut app, "see the mean", |s| s.contains("0.2600"));
    let text = grid.text();
    for expected in [
        "Model · Mean of 2 seeds",
        "-0.0200",
        "Individual runs and references",
        "Scoreboard · Best runs",
    ] {
        assert!(text.contains(expected), "{expected} missing from {text}");
    }
    assert!(
        text.lines()
            .any(|line| line.contains("Decoder · seed 2") && line.contains("0.21")),
        "{text}"
    );
    assert!(text.contains("0.3100"), "{text}");
}

#[test]
fn compass_previews_an_existing_study_and_switches_baselines_without_tracking() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let run = |folder: &str,
               method: &str,
               role: &str,
               dataset: &str,
               protocol: &str,
               seed: i32,
               score: f64,
               status: &str| {
        let path = root.join("runs").join(folder);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("results.json"),
            serde_json::json!({
                "method":method, "status":status, "role":role, "dataset":dataset,
                "evaluation_protocol":protocol, "seed":seed, "primary_metric":"recall",
                "metrics":{"recall":score,"loss":1.0-score}
            })
            .to_string(),
        )
        .unwrap();
    };
    for (name, role, value) in [
        ("Local", "reproduced_baseline", 0.30),
        ("Decoder", "candidate", 0.35),
    ] {
        for seed in 1..=2 {
            run(
                &format!("{name}-{seed}"),
                name,
                role,
                "Books",
                "test",
                seed,
                value + 0.02 * f64::from(seed),
                "done",
            );
        }
        run(
            &format!("{name}-movies"),
            name,
            role,
            "Movies",
            "test",
            1,
            value,
            "done",
        );
    }
    run(
        "failed",
        "Decoder",
        "candidate",
        "Books",
        "test",
        1,
        0.99,
        "failed",
    );
    run(
        "other",
        "Decoder",
        "candidate",
        "Books",
        "validation",
        1,
        0.95,
        "done",
    );
    for (folder, seed) in [("first", 1), ("second", 1)] {
        run(
            folder,
            "Decoder",
            "candidate",
            "Ambiguous",
            "test",
            seed,
            0.84,
            "done",
        );
    }
    run(
        "mismatch",
        "Local",
        "reproduced_baseline",
        "Games",
        "test",
        1,
        0.71,
        "done",
    );
    run(
        "other-seed",
        "Decoder",
        "candidate",
        "Games",
        "test",
        2,
        0.82,
        "done",
    );
    fs::write(
        root.join("runs/reference.json"),
        serde_json::json!([{
            "name":"Original","source":"Table 3","dataset":"Books",
            "evaluation_protocol":"test","metrics":{"recall":0.41}
        }])
        .to_string(),
    )
    .unwrap();
    let mut app = App::new(root.clone(), (156, 54));
    app.run(Command::ShowCompass);
    until(&mut app, "open Compass", |s| s.contains("It's research"));
    let at = place(&screen(&app), "It's research", false);
    click(&mut app, at);
    let at = place(&screen(&app), "Preview project brief", false);
    click(&mut app, at);
    let grid = until(&mut app, "compare the existing runs", |s| {
        s.contains("Next baseline")
    });
    let text = grid.text();
    for phrase in [
        "Decoder vs Local",
        "2 higher",
        "Different seeds",
        "Ambiguous records",
        "0.3800",
        "0.3300",
        "+0.0500",
        "No matching record",
    ] {
        assert!(text.contains(phrase), "{phrase} missing from {text}");
    }
    assert!(!text.contains("0.9900"), "{text}");
    click(&mut app, place(&grid, "Next baseline", false));
    let grid = screen(&app);
    let text = grid.text();
    for phrase in ["Original (published)", "Table 3", "-0.0300", "1 lower"] {
        assert!(text.contains(phrase), "{phrase} missing from {text}");
    }
    click(&mut app, place(&grid, "Check sources", false));
    let grid = screen(&app);
    for phrase in [
        "runs/reference.json",
        "commit unknown",
        "runs/Decoder-1/results.json",
    ] {
        assert!(
            grid.text().contains(phrase),
            "{phrase} missing from {}",
            grid.text()
        );
    }
    // The reproduction can itself be compared with the paper.
    click(&mut app, place(&grid, "Next model", false));
    let grid = screen(&app);
    assert!(grid.text().contains("Local vs Original"), "{}", grid.text());
    assert!(grid.text().contains("-0.0800"), "{}", grid.text());
    click(&mut app, place(&grid, "Reset", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "Next metric", false));
    assert!(
        screen(&app).text().contains("loss"),
        "{}",
        screen(&app).text()
    );
    assert!(app.compass().tracked(&root).is_none());
    assert!(!root.join(model::LOG).exists());
    assert!(!root.join(crate::harness::FILE_NAME).exists());
    assert!(cellix_review::todos::list(&root).is_empty());
}

#[test]
fn compass_previews_and_refreshes_an_untracked_brief_without_enrollment() {
    check_compass_previews_and_refreshes_an_untracked_brief_without_enrollment(false);
}

#[test]
fn state_compass_previews_and_refreshes_an_untracked_brief_without_enrollment() {
    check_compass_previews_and_refreshes_an_untracked_brief_without_enrollment(true);
}

fn check_compass_previews_and_refreshes_an_untracked_brief_without_enrollment(state_window: bool) {
    use crate::compass_view::{BriefAction, Hit};
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut proposal =
        crate::harness::preview("Check the first signal", &["engineering"], &[], None).unwrap();
    crate::harness::save(&root, &proposal).unwrap();
    let mut app = App::new(root.clone(), (160, 50));
    if state_window {
        app.route.set(true);
    }
    app.run(Command::ShowCompass);
    let grid = screen(&app);
    click(&mut app, place(&grid, "Preview project brief", false));
    let grid = until(&mut app, "read the untracked workspace", |s| {
        s.contains("Check the first signal")
    });
    let text = grid.text();
    for label in [
        "Read-only workspace preview",
        "Define a measurable outcome",
        "More",
        "Track this workspace",
    ] {
        assert!(text.contains(label), "{label:?} missing:\n{text}");
    }
    for label in ["Give to", "Select all", "Discuss", "Not useful"] {
        assert!(
            !text.contains(label),
            "{label:?} visible in preview:\n{text}"
        );
    }
    let rec = app
        .compass
        .preview_for(&root)
        .unwrap()
        .report
        .as_ref()
        .unwrap()
        .brief
        .recommendations[0]
        .id
        .clone();
    app.use_compass_hit(Hit::BriefAction(rec.clone(), BriefAction::Request));
    assert!(app.compass.brief_busy.is_none());
    if state_window {
        click(&mut app, place(&grid, "More", false));
    } else {
        let (more, _) = app
            .compass_page_spots()
            .0
            .into_iter()
            .find(|(_, hit)| hit == &Hit::BriefExpand(rec.clone()))
            .expect("its More");
        assert!(grid.row_text(more.y).contains("More"), "{}", grid.text());
        click(&mut app, (more.x + 1, more.y));
    }
    assert!(screen(&app).text().contains("Acceptance criteria"));
    proposal.contract.objective = "Check the second signal".into();
    fs::write(
        root.join(crate::harness::FILE_NAME),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    let grid = screen(&app);
    click(&mut app, place(&grid, "Refresh", true));
    let grid = until(&mut app, "reread the changed proposal", |s| {
        s.contains("Check the second signal")
    });
    assert!(app.compass.tracking.tracked.is_empty() && app.compass.tracking.seen.is_empty());
    assert!(app.compass.projects.is_empty());
    assert!(!root.join(model::LOG).exists());
    assert!(cellix_review::todos::list(&root).is_empty());
    // The contract's file waits behind its finding's Sources.
    click(&mut app, place(&grid, "Sources (", false));
    let grid = screen(&app);
    click(&mut app, place(&grid, "harness.json", true));
    let active = if state_window {
        let id = app.route.window(|w| w.active()).flatten().unwrap();
        app.editors.iter().position(|e| e.object == id).unwrap()
    } else {
        app.active()
    };
    assert!(
        app.editors[active]
            .buffer
            .path()
            .unwrap()
            .ends_with(crate::harness::FILE_NAME)
    );
}

#[test]
fn opening_an_untracked_project_in_compass_lands_on_its_read_only_brief() {
    let (tracked, mut spaces) = tracked_window((170, 50));
    let other = tempfile::tempdir().unwrap();
    let local = dunce::canonicalize(other.path()).unwrap();
    fs::write(
        local.join("PLAN.md"),
        "# Plan\n\n## Objective\nReconcile two ledgers.\n",
    )
    .unwrap();
    spaces.open(local.clone());
    spaces.switch(0);
    spaces.app_mut().run(Command::CompassAllProjects);
    let list = window_until(&mut spaces, "opened All projects", |t| {
        t.contains("Open brief")
    });
    press(&mut spaces, place(&list, "Open brief", false));
    let grid = window_until(&mut spaces, "opened the selected workspace's brief", |t| {
        t.contains("Read-only workspace preview") && t.contains("Reconcile two ledgers")
    });
    assert!(spaces.layer.is_none());
    assert_eq!(spaces.app().workspace.root(), local);
    let text = grid.text();
    assert!(text.contains("Track this workspace"), "{text}");
    assert_eq!(text.matches("Reconcile two ledgers.").count(), 1, "{text}");
    assert!(!text.contains("Nothing recorded yet."), "{text}");
    assert!(
        text.contains("Its acceptance requires") && text.contains("supporting evidence."),
        "{text}"
    );
    // Where the scope was read waits behind its Sources.
    assert!(!text.contains("PLAN.md"), "{text}");
    press(&mut spaces, place(&grid, "Sources (", false));
    let text = window_screen(&spaces).text();
    assert!(text.contains("PLAN.md"), "{text}");
    assert!(spaces.app().compass().tracked(&local).is_none());
    assert!(!local.join(model::LOG).exists());
    assert!(!local.join(crate::harness::FILE_NAME).exists());
    assert!(cellix_review::todos::list(&local).is_empty());
    assert_ne!(tracked.path(), local);
    spaces.app_mut().run(Command::CompassAllProjects);
    let list = window_until(&mut spaces, "returned to All projects", |t| {
        t.contains("Open brief")
    });
    let name = local.file_name().unwrap().to_str().unwrap();
    press(
        &mut spaces,
        place(&list, &format!("{name} isn't tracked."), false),
    );
    window_until(&mut spaces, "opened the workspace by name", |t| {
        t.contains("Read-only workspace preview") && t.contains("Reconcile two ledgers")
    });
    assert!(spaces.app().compass().tracked(&local).is_none());
}

/// What an agent's hooks would say, for the agent named `name`.
#[cfg(unix)]
fn member_says(app: &mut App, name: &str, state: cellix_agent::AgentState) {
    app.serve(cellix_agent::Request::Agent(cellix_agent::AgentEvent {
        session: format!("s-{name}"),
        agent: "Claude Code".into(),
        state,
        detail: String::new(),
        folder: String::new(),
        pid: None,
        transcript: String::new(),
        name: name.into(),
        prompt: String::new(),
        by: None,
    }));
}

/// Polls until the window says `words`.
#[cfg(unix)]
fn said(app: &mut App, words: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let message = app.message.borrow().clone();
        if message.contains(words) {
            return;
        }
        assert!(Instant::now() < deadline, "never said {words:?}: {message}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
const SUMMARY_FIRST: &str = "The project has shipped its first useful release, and its store \
    is settled on a single file because one person needs no more than that. The plan has since \
    moved towards syncing over plain web requests, with offline use first.";
#[cfg(unix)]
const SUMMARY_NEXT: &str = "What remains unvalidated is whether sync holds up offline: nothing \
    yet records a test of it. The most valuable next steps are to check the retry loop under a \
    dropped connection, confirm the plan change, and record how sync was accepted.";

/// The summary an agent would save after reading `cellix compass brief prompt`: two plain
/// paragraphs, each citing the facts it rests on, checked as the CLI checks it.
#[cfg(unix)]
fn write_summary(root: &Path, by: &str) {
    use cellix_review::brief_synthesis;
    let tracked = model::Tracked::new(root, model::Kind::Product);
    let project = crate::compass::read_project(&tracked, crate::compass::now_ms());
    let brief = model::brief::read(&project);
    let ids: Vec<&str> = brief.facts.iter().map(|f| f.id.as_str()).collect();
    assert!(ids.contains(&"what-shipped"), "{ids:?}");
    let text = serde_json::json!({"version": 2, "revision": brief_synthesis::revision(&brief),
        "paragraphs": [{"text": SUMMARY_FIRST, "evidence": ["counts", "what-shipped"]},
                       {"text": SUMMARY_NEXT, "evidence": ["decisions-and-trade-offs"]}]});
    brief_synthesis::save_project(
        &project,
        by,
        brief_synthesis::parse(text.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
}

/// A catch-up whose agent didn't write the Brief's summary as its last step is asked for
/// it once more when it finishes, by message, and once only. What it saves is the Brief's
/// first words: the summary with its agent and time, its cited facts a press away, and no
/// ids in its prose; the catch-up's tab then closes, its work done.
#[test]
#[cfg(unix)]
fn a_finished_catch_up_asks_its_agent_for_the_summary_once() {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((170, 60));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    click(&mut app, on_row(&grid, "Not now", "Start"));
    agent_shows(&mut app, "noted two");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.catch_up.as_ref().is_some_and(|run| run.work_sent()) {
        assert!(
            Instant::now() < deadline,
            "its start never said the work went in"
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    agent_says(&mut app, AgentState::Working, "Working");
    app.poll();
    agent_says(&mut app, AgentState::Idle, "Finished");
    said(&mut app, "finished catching up");
    // No summary came with it: its agent is asked, by message, once.
    agent_shows(&mut app, "got: Write the Compass Brief's summary");
    let asked = || {
        model::load(dir.path())
            .into_iter()
            .filter(|l| l.kind == cellix_review::brief_synthesis::REQUEST)
            .count()
    };
    assert_eq!(asked(), 1);
    assert!(app.compass.writing_summary.is_some());

    // It saves one, and its turn ends.
    write_summary(dir.path(), "Claude Code");
    agent_says(&mut app, AgentState::Working, "Working");
    app.poll();
    agent_says(&mut app, AgentState::Idle, "Finished");
    said(&mut app, "Claude Code wrote the Brief's summary");
    assert_eq!(
        app.member_index("catch-up"),
        None,
        "the catch-up's tab closes once its summary turn is over"
    );
    assert!(app.compass.writing_summary.is_none());

    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    // The sidebar's Brief, not the word in the agent's request beside it.
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).trim_start().starts_with("Brief "))
        .expect("the sidebar's Brief");
    let x = grid.row_text(y).find("Brief").unwrap() as u16;
    click(&mut app, (x, y));
    let grid = until(&mut app, "showed the summary", |t| {
        t.contains("By Claude Code") && t.contains("Evidence (")
    });
    let text = grid.text();
    for words in [
        "has shipped its first useful release",
        "Findings",
        "What shipped",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("No summary yet"), "{text}");
    assert!(!text.contains(".cellix/compass.jsonl"), "{text}");
    click(&mut app, place(&grid, "Evidence (", false));
    let grid = screen(&app);
    assert!(grid.text().contains("Hide evidence"), "{}", grid.text());
    assert!(
        grid.text().contains("is a product project"),
        "{}",
        grid.text()
    );

    // Later polls don't ask again for the same catch-up.
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(asked(), 1);
    assert!(app.briefing.is_none(), "nothing asks it again");
}

/// Write summary on the Brief starts the person's agent with the request as its work, once:
/// while it writes, the Brief says so and offers no second start; its summary saved and its
/// turn over, its tab is stopped and the summary leads the Brief. Evidence that then changes
/// keeps the paragraphs that still hold, marked as earlier, with Update summary.
#[test]
#[cfg(unix)]
fn write_summary_on_the_brief_runs_the_agent_once_and_shows_what_it_wrote() {
    check_write_summary_on_the_brief_runs_the_agent_once_and_shows_what_it_wrote(false);
}

#[test]
#[cfg(unix)]
fn state_write_summary_on_the_brief_runs_the_agent_once_and_shows_what_it_wrote() {
    check_write_summary_on_the_brief_runs_the_agent_once_and_shows_what_it_wrote(true);
}

#[cfg(unix)]
fn check_write_summary_on_the_brief_runs_the_agent_once_and_shows_what_it_wrote(
    state_window: bool,
) {
    use cellix_agent::AgentState;
    let (dir, mut app) = catch_up_project((170, 60));
    if state_window {
        app.route.set(true);
    }
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "offered a summary", |t| {
        t.contains("Write summary")
    });
    let text = grid.text();
    assert!(
        text.contains("No summary yet. Claude Code, your Default agent,"),
        "{text}"
    );
    // The headline is the project's standing, not its last commit's subject.
    assert!(text.contains("has shipped one release, 0.1.0"), "{text}");
    let root = if state_window {
        state::page(&app).project.unwrap()
    } else {
        app.compass_page.as_ref().unwrap().project.clone().unwrap()
    };
    let headline = &app.compass.briefs[&root].summary;
    assert!(!headline.contains("Fix the sync retry loop"), "{headline}");
    click(&mut app, place(&grid, "Write summary", false));
    let index = {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            app.poll();
            if let Some(index) = app.member_index("brief") {
                break index;
            }
            assert!(Instant::now() < deadline, "no brief tab");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.dock.sessions[index]
        .lines()
        .concat()
        .contains("argv: Write the Compass Brief's summary")
    {
        assert!(Instant::now() < deadline, "the agent never had its work");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let grid = until(&mut app, "said it writes", |t| {
        t.contains("Claude Code is writing the summary")
    });
    assert!(!grid.text().contains("Write summary"), "{}", grid.text());
    // Even a duplicate request reaching the server must not start another agent.
    app.use_compass_hit(crate::compass_view::Hit::BriefWrite);
    assert!(app.member_index("brief-2").is_none(), "started twice");
    let requests = model::load(dir.path())
        .into_iter()
        .filter(|l| l.kind == cellix_review::brief_synthesis::REQUEST)
        .count();
    assert_eq!(requests, 1);

    write_summary(dir.path(), "Claude Code");
    member_says(&mut app, "brief", AgentState::Working);
    app.poll();
    member_says(&mut app, "brief", AgentState::Idle);
    said(&mut app, "Claude Code wrote the Brief's summary");
    let grid = until(&mut app, "showed the summary", |t| {
        t.contains("By Claude Code")
    });
    assert!(!grid.text().contains("Write summary"), "{}", grid.text());
    let deadline = Instant::now() + Duration::from_secs(30);
    while app
        .member_index("brief")
        .is_some_and(|i| app.doing(i) != crate::team_core::Doing::Exited)
    {
        assert!(Instant::now() < deadline, "its agent was never stopped");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }

    // A new release moves the evidence: the paragraph citing what shipped is left out, the
    // one that still holds stays, as earlier, and the summary can be updated.
    fs::write(
        dir.path().join("CHANGELOG.md"),
        "# Changelog\n\n## [0.2.0] - 2026-02-01\n\nSync works offline.\n\n\
         ## [0.1.0] - 2026-01-01\n\nThe first useful release.\n",
    )
    .unwrap();
    app.handle(Event::Key(cellix_input::KeyEvent::plain(
        cellix_input::Key::Char('r'),
    )));
    let grid = until(&mut app, "marked it earlier", |t| {
        t.contains("Earlier summary by Claude Code")
    });
    let text = grid.text();
    assert!(text.contains("evidence has changed since"), "{text}");
    assert!(text.contains("Update summary"), "{text}");
    assert!(text.contains("What remains unvalidated"), "{text}");
    assert!(
        !text.contains("has shipped its first useful release, and"),
        "{text}"
    );
}

/// The agent Settings calls the Default agent is the one Compass writes summaries and
/// catches up with, and both say so in those words: Settings' note names Compass among what
/// it answers, the Brief offers the summary from "your Default agent", and the catch-up card
/// says the Default agent reads the history.
#[test]
#[cfg(unix)]
fn the_default_agent_has_one_name_in_settings_and_compass() {
    let (_dir, mut app) = catch_up_project((170, 60));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "offered a catch-up", |t| t.contains("Not now"));
    assert!(
        grid.text().contains("Your Default agent"),
        "{}",
        grid.text()
    );
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "offered a summary", |t| {
        t.contains("Write summary")
    });
    assert!(
        grid.text().contains("Claude Code, your Default agent,"),
        "{}",
        grid.text()
    );
    app.run(Command::OpenSettings);
    let integrations = {
        let page = app.settings_page.as_ref().unwrap();
        let section = crate::settings_page::Section::Integrations;
        let spots = page.controls(app.sheet_area());
        spots
            .iter()
            .find(|(_, c)| *c == crate::settings_page::Control::Section(section))
            .unwrap()
            .0
    };
    click(&mut app, (integrations.x + 1, integrations.y));
    let text = screen(&app).text();
    assert!(text.contains("Default agent"), "{text}");
    assert!(
        text.contains("Answers Ask, Polish, Validate and Compass."),
        "{text}"
    );
}

/// Polls until the Default agent was started on the summary by itself, or `wait` passes;
/// true when it was.
#[cfg(unix)]
fn started_by_itself(app: &mut App, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        app.poll();
        if app.briefing.is_some() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Ask Compass on the Brief: a question typed in its field and asked with Enter starts the
/// Default agent in the side pane, told to answer it from `cellix compass ask`; while it
/// works the Brief says so under the question. The answer it saves, which Compass checks,
/// shows under the question as points with who wrote it, and its sources a press away.
#[test]
#[cfg(unix)]
fn ask_compass_answers_on_the_brief_with_its_sources() {
    check_ask_compass_answers_on_the_brief_with_its_sources(false);
}

#[test]
#[cfg(unix)]
fn state_ask_compass_answers_on_the_brief_with_its_sources() {
    check_ask_compass_answers_on_the_brief_with_its_sources(true);
}

#[cfg(unix)]
fn check_ask_compass_answers_on_the_brief_with_its_sources(state_window: bool) {
    use cellix_agent::AgentState;
    use cellix_input::{Key, KeyEvent};
    let (dir, mut app) = catch_up_project((170, 60));
    if state_window {
        app.route.set(true);
    }
    app.run(Command::CompassTrack);
    until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    app.run(Command::CompassAsk);
    until(&mut app, "showed Ask Compass", |t| {
        t.contains("Ask Compass") && t.contains("Where are we on")
    });
    if state_window {
        assert!(state::page(&app).brief.typing);
    } else {
        assert!(app.compass_page.as_ref().unwrap().brief.typing);
    }
    for c in "Where are we on sync?".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    let lines = model::load(dir.path());
    let asked = cellix_review::compass_ask::asked(&lines);
    assert_eq!(asked.len(), 1, "the question is kept");
    assert_eq!(asked[0].question, "Where are we on sync?");
    let id = asked[0].id.clone();
    agent_shows_in(&mut app, "ask", "argv: Answer the person's question");
    until(&mut app, "said it's answering", |t| {
        t.contains("Where are we on sync?") && t.contains("Claude Code is answering")
    });

    // What the agent would submit after reading `cellix compass ask --question`.
    let tracked = model::Tracked::new(dir.path(), model::Kind::Product);
    let project = crate::compass::read_project(&tracked, crate::compass::now_ms());
    let brief = model::brief::read(&project);
    let answer = serde_json::json!({"question": id,
        "revision": cellix_review::brief_synthesis::revision(&brief),
        "points": [{"text": "Its first useful release has shipped, and sync is what the work turns to next.",
                    "evidence": ["what-shipped"]}]});
    cellix_review::compass_ask::save(&project, "Claude Code", answer.to_string().as_bytes())
        .unwrap();
    member_says(&mut app, "ask", AgentState::Working);
    app.poll();
    member_says(&mut app, "ask", AgentState::Idle);
    said(&mut app, "Claude Code answered");
    assert!(app.briefing.is_none());
    let grid = until(&mut app, "showed the answer", |t| {
        t.contains("Its first useful release has shipped") && t.contains("Sources (1)")
    });
    assert!(grid.text().contains("By Claude Code"), "{}", grid.text());
    assert!(!grid.text().contains("is answering"), "{}", grid.text());
    click(&mut app, place(&grid, "Sources (1)", false));
    let text = screen(&app).text();
    assert!(text.contains("What shipped:"), "{text}");
}

/// A decision noted from the person's answer to an agent says so on its card, and once
/// its session's work is linked to it, the detail on the map says what that work changed.
#[test]
fn a_decision_noted_from_your_answer_says_so_and_what_it_changed() {
    check_a_decision_noted_from_your_answer_says_so_and_what_it_changed(false);
}

#[test]
fn state_a_decision_noted_from_your_answer_says_so_and_what_it_changed() {
    check_a_decision_noted_from_your_answer_says_so_and_what_it_changed(true);
}

fn check_a_decision_noted_from_your_answer_says_so_and_what_it_changed(state_window: bool) {
    let dir = project();
    let id = model::note(
        dir.path(),
        NoteKind::Decision,
        NewNote {
            title: "Link lifetime: A week".into(),
            why: "Links that expire leak less".into(),
            by: "Claude Code".into(),
            captured: Some("answer".into()),
            session: Some("s1".into()),
            ..NewNote::default()
        },
    )
    .unwrap();
    let note = model::notes(dir.path())
        .into_iter()
        .find(|n| n.id == id)
        .unwrap();
    model::link(dir.path(), &note, model::LINK_FILE, "src/link.rs").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (170, 50));
    if state_window {
        app.route.set(true);
    }
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "showed the card", |t| t.contains("Your answer"));
    let text = grid.text();
    assert!(text.contains("Noted from your answer to"), "{text}");
    assert!(text.contains("Yes, record it"), "{text}");
    let root = app
        .compass
        .tracked(app.workspace.root())
        .unwrap()
        .folder
        .clone();
    let index = app
        .compass
        .project(&root)
        .unwrap()
        .events
        .iter()
        .position(|e| e.id == id)
        .unwrap();
    if state_window {
        click(&mut app, place(&grid, "Map", false));
        assert_eq!(state::page(&app).selected, Some(index));
    } else {
        app.use_compass_hit(crate::compass_view::Hit::Open(
            root,
            crate::compass_view::View::Map,
            Some(index),
        ));
    }
    let grid = until(&mut app, "showed the decision", |t| {
        t.contains("More detail: where this comes from")
    });
    click(
        &mut app,
        place(&grid, "More detail: where this comes from", false),
    );
    let text = screen(&app).text();
    assert!(
        text.contains("Changed") && text.contains("src/link.rs"),
        "{text}"
    );
}

/// Compass summaries in Settings keeps the summary current by itself: off by default, the
/// Brief saying it's updated when asked, with a link to the setting. On, at one a day, a
/// release that moves the evidence past the summary starts the Default agent on it once,
/// kept in the log as Compass's own request; what it writes leads the Brief again. A second
/// move the same day starts nothing: the cap holds, counted from the log.
#[test]
#[cfg(unix)]
fn the_summary_keeps_itself_current_within_the_days_cap() {
    use cellix_agent::AgentState;
    use cellix_review::brief_synthesis;
    let (dir, mut app) = catch_up_project((170, 60));
    app.compass.summary_quiet = Some(0);
    app.run(Command::CompassTrack);
    write_summary(dir.path(), "Claude Code");
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    until(&mut app, "showed the summary", |t| {
        t.contains("By Claude Code") && t.contains("Updated when you ask.")
    });
    let release = |version: &str| {
        fs::write(
            dir.path().join("CHANGELOG.md"),
            format!(
                "# Changelog\n\n## [{version}] - 2026-02-01\n\nSync works offline.\n\n\
                 ## [0.1.0] - 2026-01-01\n\nThe first useful release.\n"
            ),
        )
        .unwrap();
    };
    // Off, the default: the evidence moves and nothing starts.
    release("0.2.0");
    app.compass.read();
    until(&mut app, "saw the summary go out of date", |t| {
        t.contains("Earlier summary by Claude Code")
    });
    assert!(!started_by_itself(&mut app, Duration::from_millis(600)));

    // The link opens the setting.
    let grid = screen(&app);
    click(&mut app, place(&grid, "Keep it current", false));
    let text = screen(&app).text();
    assert!(text.contains("Compass summaries"), "{text}");
    assert!(
        text.contains("1 a day") && text.contains("6 a day"),
        "{text}"
    );
    let settings = app.settings_page.as_ref().unwrap();
    let (rect, _) = settings
        .controls(app.sheet_area())
        .into_iter()
        .find(|(_, c)| *c == crate::settings_page::Control::CompassSummaries("1"))
        .expect("1 a day");
    click(&mut app, (rect.x + 1, rect.y));
    assert_eq!(app.settings.compass_summaries.as_deref(), Some("1"));
    app.settings_page = None;

    // On: the evidence that moved while it was off starts the agent, once.
    let started = started_by_itself(&mut app, Duration::from_secs(30));
    let root = app.workspace.root().to_path_buf();
    assert!(
        started,
        "Compass never started the agent: a_day={} fresh={} current={:?} briefing={} catch_up={} \
         project={:?} watch={:?} brief={} tracked={}",
        app.compass.summaries_a_day,
        app.compass.fresh,
        app.compass.current_syntheses,
        app.briefing.is_some(),
        app.catch_up.is_some(),
        app.compass
            .project(&root)
            .map(|p| p.brief_synthesis.is_some()),
        app.compass.watch,
        app.compass.briefs.contains_key(&root),
        app.compass.tracked(&root).is_some(),
    );
    let auto = || {
        let lines = model::load(dir.path());
        brief_synthesis::auto_requests_since(&lines, 0)
    };
    assert_eq!(auto(), 1);
    said(&mut app, "bringing");
    write_summary(dir.path(), "Claude Code");
    member_says(&mut app, "brief", AgentState::Working);
    app.poll();
    member_says(&mut app, "brief", AgentState::Idle);
    said(&mut app, "Claude Code wrote the Brief's summary");
    assert!(app.briefing.is_none());
    let root = app
        .compass
        .tracked(app.workspace.root())
        .unwrap()
        .folder
        .clone();
    app.open_project_compass(root);
    let grid = until(&mut app, "showed the new summary", |t| {
        t.contains("By Claude Code") && t.contains("once a day at most")
    });
    assert!(!grid.text().contains("Earlier summary"), "{}", grid.text());

    // Moved again the same day: the cap of one holds.
    release("0.3.0");
    app.compass.read();
    until(&mut app, "saw the summary go out of date again", |t| {
        t.contains("Earlier summary by Claude Code")
    });
    assert!(!started_by_itself(&mut app, Duration::from_millis(600)));
    assert_eq!(auto(), 1);
}

/// With no agent installed, the Brief is the facts Compass read, said to be so: the
/// headline from the evidence and a note that a summary needs an agent, with no button;
/// where each finding was read waits behind its Sources.
#[test]
#[cfg(unix)]
fn without_an_agent_the_brief_is_the_facts_and_says_a_summary_needs_one() {
    let dir = project();
    let bin = dir.path().join("empty-bin");
    fs::create_dir_all(&bin).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (170, 50));
    app.side_path = Some(bin.into_os_string());
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "read the brief", |t| {
        t.contains("Checked") && t.contains("No summary yet")
    });
    let text = grid.text();
    assert!(
        text.contains("No summary yet: one needs an agent"),
        "{text}"
    );
    assert!(text.contains("Latest evidence"), "{text}");
    assert!(!text.contains("Write summary"), "{text}");
    assert!(text.contains("has shipped one release, 0.1.0"), "{text}");
    assert!(text.contains("Sources ("), "{text}");
    assert!(
        !text.contains("CHANGELOG.md"),
        "sources wait for a press:\n{text}"
    );
}

/// A status, as an agent now writes it, leads the Brief as an agent answers "where does it
/// stand?": its bottom line, then each section's heading over its points, each a bullet,
/// with the project's files it read beside the facts under Evidence.
#[test]
#[cfg(unix)]
fn the_brief_shows_a_status_as_a_bottom_line_and_sections_of_points() {
    use cellix_review::brief_synthesis;
    let dir = project();
    let bin = dir.path().join("empty-bin");
    fs::create_dir_all(&bin).unwrap();
    let tracked = model::Tracked::new(dir.path(), model::Kind::Product);
    let project = crate::compass::read_project(&tracked, crate::compass::now_ms());
    let brief = model::brief::read(&project);
    let text = serde_json::json!({"version": 3, "revision": brief_synthesis::revision(&brief),
    "bottom_line": {"text": SUMMARY_FIRST, "evidence": ["counts", "what-shipped"]},
    "sections": [
        {"heading": "Sync", "points": [
            {"text": SUMMARY_NEXT, "evidence": ["decisions-and-trade-offs"]}]},
        {"heading": "Next", "points": [
            {"text": "Check the retry loop under a dropped connection.", "evidence": ["CHANGELOG.md"]},
            {"text": "Record how sync was accepted.", "evidence": ["decisions-and-trade-offs"]}]}
    ]});
    brief_synthesis::save_project(
        &project,
        "Claude Code",
        brief_synthesis::parse(text.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (170, 60));
    app.side_path = Some(bin.into_os_string());
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "showed the status", |t| {
        t.contains("By Claude Code")
    });
    let rows: Vec<String> = (0..grid.height()).map(|y| grid.row_text(y)).collect();
    let row = |words: &str| {
        rows.iter()
            .position(|r| r.contains(words))
            .unwrap_or_else(|| panic!("{words:?} missing:\n{}", rows.join("\n")))
    };
    let (bottom, sync, point, next, check, record) = (
        row("The project has shipped its first useful release"),
        row("Sync "),
        row("What remains unvalidated"),
        row("Next "),
        row("Check the retry loop"),
        row("Record how sync was accepted"),
    );
    assert!(bottom < sync && sync < point && point < next && next < check);
    assert!(!rows[bottom].contains('•'), "the bottom line is no point");
    for at in [point, check, record] {
        assert!(rows[at].contains('•'), "{}", rows[at]);
    }
    assert_eq!(record, check + 1, "a section's points are a list");
    // A row before a heading, in the page's column (the sidebar has its own rows).
    let column = rows[sync].find("Sync").unwrap();
    let above: String = rows[sync - 1].chars().skip(column).collect();
    assert!(above.trim().is_empty(), "a row before a heading: {above:?}");
    // Its evidence, a row under the last point: the facts it cites and the file it read.
    let evidence = row("Evidence (");
    assert_eq!(evidence, record + 2, "a row apart from the last section");
    let grid = screen(&app);
    click(&mut app, place(&grid, "Evidence (", false));
    let text = screen(&app).text();
    assert!(text.contains("Read from the project's files:"), "{text}");
    assert!(text.contains("CHANGELOG.md"), "{text}");
}

/// Whether the tab row starts with the sidebar's button showing `icon`, in its columns.
fn tabs_start_with(app: &App, icon: cellix_render::Icon) -> bool {
    let unit = cellix_render::UNIT;
    let main = app.main_area();
    screen(app).paint.iter().any(|p| {
        matches!(p, cellix_render::Paint::Icon { icon: drawn, bounds, .. }
            if *drawn == icon && bounds.y >= 0 && bounds.y < unit
                && bounds.x >= i32::from(main.x) * unit
                && bounds.x + bounds.w <= i32::from(main.x + super::MENU_BUTTON) * unit)
    })
}

/// A project's page in front, the tab row still starts with the sidebar's button, drawn and
/// working: with the sidebar hidden it brings it back, in a wide window and in a narrow one,
/// where the button at the views' end hid it. Before, the page drew its own tab row without it,
/// and took the press as one on itself, while the pointer still named it. Settings' page,
/// alone on its tab row as well, keeps it too.
#[test]
fn a_project_page_keeps_the_sidebars_button_at_the_start_of_the_tabs() {
    use cellix_render::Icon;
    let dir = project();
    let open = |size: (u16, u16)| {
        let mut app = App::new(dir.path().to_path_buf(), size);
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
        app.run(Command::CompassTrack);
        until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
        app.open_project_compass(dir.path().to_path_buf());
        until(&mut app, "opened the project", |t| {
            t.contains("All projects")
        });
        assert!(app.compass_page.is_some(), "the page is in front");
        app
    };

    // Wide, with the sidebar hidden: Show Sidebar starts the tabs, and brings it back.
    let mut app = open((160, 44));
    app.handle(Event::Key(cellix_input::KeyEvent::ctrl('b')));
    assert!(app.sidebar_area().is_none(), "hidden");
    assert!(app.compass_page.is_some(), "the page stays");
    assert!(
        tabs_start_with(&app, Icon::ShowSidebar),
        "the tabs start with Show Sidebar:\n{}",
        screen(&app).text()
    );
    let x = app.main_area().x + 1;
    point_at(&mut app, x, 0);
    let said: String = (screen(&app).paint.iter())
        .filter_map(|p| match p {
            cellix_render::Paint::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(said.contains("Show Sidebar"), "named: {said}");
    click(&mut app, (x, 0));
    assert!(
        app.sidebar_area().is_some(),
        "a press brings the sidebar back"
    );
    assert!(app.compass_page.is_some(), "with the page still in front");

    // Under 90 columns a page hides the sidebar behind its button, as a file does under 70.
    let app = open((super::COMPACT_WIDTH + 2, 40));
    assert!(
        app.sidebar_area().is_none(),
        "a page at 72 columns has no sidebar"
    );
    assert!(
        tabs_start_with(&app, Icon::ShowSidebar),
        "the way to it is the button at the start of the tabs"
    );

    // Narrow, the sidebar showing: Hide Sidebar ends its views' row, which has room for
    // it now Settings is on the bar at the foot, and hides it.
    let mut app = open((super::PAGE_COMPACT_WIDTH + 2, 40));
    assert!(app.sidebar_area().is_some(), "shown");
    assert!(
        !tabs_start_with(&app, Icon::HideSidebar),
        "the tabs don't start with Hide Sidebar:\n{}",
        screen(&app).text()
    );
    let hide = app.sidebar_hide().expect("Hide Sidebar ends the views");
    click(&mut app, (hide.x + 1, 0));
    assert!(app.sidebar_area().is_none(), "a press hides the sidebar");
    assert!(
        tabs_start_with(&app, Icon::ShowSidebar),
        "and the way back is there"
    );

    // Settings' page, the sidebar hidden: the same button, the same press.
    app.run(Command::OpenSettings);
    assert!(app.settings_page.is_some(), "Settings in front");
    assert!(
        tabs_start_with(&app, Icon::ShowSidebar),
        "Settings keeps it"
    );
    let x = app.main_area().x + 1;
    click(&mut app, (x, 0));
    assert!(
        app.sidebar_area().is_some(),
        "a press over Settings brings it back"
    );
}

#[test]
fn desktop_compass_reuses_tracked_projects_management_and_timeline() {
    let (_dir, mut spaces) = tracked_window((170, 50));
    spaces.app_mut().use_desktop("dark".into());
    spaces.desktop_projects(true);
    let grid = window_screen(&spaces);
    let text = grid.text();
    for label in [
        "All projects",
        "1 project tracked",
        "Manage",
        "SINCE YOU LAST LOOKED",
        "WHERE EACH ONE IS",
        "Today",
        "Fix the sync retry loop.",
    ] {
        assert!(text.contains(label), "{label} missing in {text}");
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
    assert!(spaces.app().compass_page.is_some());
}

#[cfg(test)]
mod standing;
mod state;

/// Compass's item says what needs the person as the bell does (#154): its icon in the amber
/// with a dot on its corner and the count in the amber, not a grey icon, a dot of its own and
/// the count after it.
#[test]
fn compass_in_the_bar_wears_the_bells_form_when_something_needs_you() {
    use cellix_render::{FontMeasure, Icon, Paint, UNIT};
    let (_dir, mut spaces) = tracked_window((140, 30));
    spaces
        .app_mut()
        .set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    let grid = window_screen(&spaces);
    let attention = spaces.app().theme().attention;
    let foot = i32::from(spaces.size().1 - 3) * UNIT;
    let (icon_at, icon_colour) = grid
        .paint
        .iter()
        .find_map(|p| match p {
            Paint::Icon {
                bounds,
                icon: Icon::Compass,
                color,
            } if bounds.y >= foot => Some((*bounds, *color)),
            _ => None,
        })
        .expect("Compass's icon in the bar");
    assert_eq!(icon_colour, attention, "its icon is amber");
    // A dot of the amber on the icon's top right corner, and none of its own after it (the
    // bell's, further on, is not Compass's).
    let dots: Vec<_> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(f),
                ..
            } if *f == attention
                && bounds.y >= foot
                && bounds.w < UNIT * 2
                && (icon_at.x..=icon_at.x + icon_at.w + UNIT * 2).contains(&bounds.x) =>
            {
                Some(*bounds)
            }
            _ => None,
        })
        .collect();
    assert_eq!(dots.len(), 1, "one dot: {dots:?}");
    let dot = dots[0];
    let (icon_right, icon_top) = (icon_at.x + icon_at.w, icon_at.y);
    assert!(
        dot.x + dot.w / 2 >= icon_right - UNIT * 3 / 4 && dot.x <= icon_right + UNIT / 2,
        "on the icon's right edge: dot {dot:?}, icon {icon_at:?}"
    );
    assert!(dot.y <= icon_top + icon_at.h / 2, "on its upper half");
    // Open, it's plain with no dot, as the bell is while the inbox shows. Resized first, as a
    // window that changes its cells is, so its foot is laid out for them.
    spaces.handle(Event::Resize(140, 30));
    let item = spaces.app().status_compass().expect("Compass's item");
    let row = spaces.app().size().1 - 1;
    press(&mut spaces, (item.0 + 1, row));
    let grid = window_screen(&spaces);
    assert_eq!(
        spaces.layer.as_ref().map(|l| l.tab),
        Some(Tab::Projects),
        "pressed at {item:?} on row {row} of {:?}: {}",
        spaces.app().size(),
        grid.text()
    );
    let (icon_at, icon_colour) = (grid.paint.iter())
        .find_map(|p| match p {
            Paint::Icon {
                bounds,
                icon: Icon::Compass,
                color,
            } if bounds.y >= foot => Some((*bounds, *color)),
            _ => None,
        })
        .expect("Compass's icon in the bar");
    assert_ne!(icon_colour, attention, "plain while it's open");
    assert!(
        !grid
            .paint
            .iter()
            .any(|p| matches!(p, Paint::Panel { bounds, fill: Some(f), .. }
            if *f == attention
                && bounds.y >= foot
                && bounds.w < UNIT * 2
                && (icon_at.x..=icon_at.x + icon_at.w + UNIT * 2).contains(&bounds.x))),
        "no dot while it's open"
    );
}

/// A message on the bar beside Compass's "N need you" runs out of room at 100 columns. It is
/// cut at a word with an ellipsis, never mid-word with a cell gone from inside it, and the
/// Compass item stays whole beside it rather than being drawn over (the PTY tests showed
/// "open the pic ure and copy it" with a decision waiting).
#[test]
fn a_long_message_beside_compass_is_cut_at_a_word_with_an_ellipsis() {
    let (_dir, spaces) = tracked_window((100, 30));
    let message = "Saved the screenshot to the folder, open the picture and copy it into the report before the review starts";
    spaces.app().say(message);
    let grid = window_screen(&spaces);
    let row = grid.row_text(spaces.app().size().1 - 1);
    assert!(row.contains("1 needs you"), "{row}");
    let (before, after) = row
        .split_once('…')
        .unwrap_or_else(|| panic!("no ellipsis: {row}"));
    // The Compass item stands whole after the cut, and nothing of the message is past it.
    let compass = spaces.app().status_compass().expect("Compass's item");
    assert!(
        after.contains("Compass") && !after.contains("the report"),
        "{row}"
    );
    assert!(row.chars().count() > usize::from(compass.0), "{row}");
    let said = before
        .split_once("main")
        .map_or(before, |(_, rest)| rest)
        .trim();
    let words: Vec<&str> = message.split(' ').collect();
    let kept: Vec<&str> = said.split(' ').filter(|w| !w.is_empty()).collect();
    assert!(kept.len() >= 4, "most of the room is used: {row}");
    assert!(!kept.is_empty() && kept.len() < words.len(), "{row}");
    assert!(
        kept.iter().zip(&words).all(|(a, b)| a == b),
        "whole words, none with a cell gone: {row}"
    );
}

/// A recommendation's one main action is Give (to-do #58): one press makes it the to-do
/// `brief-<id>` and gives it to the default agent, a new one here, which starts with it as its
/// first prompt; the to-do is then in progress with that agent as its owner. Request work and
/// Schedule work are gone, and More holds Add as a to-do.
#[cfg(unix)]
#[test]
fn a_recommendation_is_given_to_an_agent_from_its_one_button() {
    check_a_recommendation_is_given_to_an_agent_from_its_one_button(false);
}

#[test]
#[cfg(unix)]
fn state_a_recommendation_is_given_to_an_agent_from_its_one_button() {
    check_a_recommendation_is_given_to_an_agent_from_its_one_button(true);
}

#[cfg(unix)]
fn check_a_recommendation_is_given_to_an_agent_from_its_one_button(state_window: bool) {
    use super::start::tests::{heard, stand_in};
    let dir = project();
    let proposal =
        crate::harness::preview("Ship offline sync", &["engineering"], &[], None).unwrap();
    crate::harness::save(dir.path(), &proposal).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (180, 70));
    app.agents.pretend_installed(&["codex"]);
    let file = stand_in(&mut app, dir.path(), "agent");
    if state_window {
        app.route.set(true);
    }
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "read the project", |t| t.contains("THIS PROJECT"));
    click(&mut app, place(&grid, "Brief", false));
    let grid = until(&mut app, "showed recommendations", |t| {
        t.contains("Define a measurable outcome")
    });
    let text = grid.text();
    assert!(text.contains("[Give to Codex ▾]"), "{text}");
    for gone in ["Request work", "Schedule work"] {
        assert!(!text.contains(gone), "{gone:?}:\n{text}");
    }
    let root = if state_window {
        state::page(&app).project.unwrap()
    } else {
        app.compass_page.as_ref().unwrap().project.clone().unwrap()
    };
    let rec = app.compass.briefs[&root]
        .recommendations
        .iter()
        .find(|r| r.title == "Define a measurable outcome")
        .unwrap()
        .clone();
    // Its to-do, as Compass makes it on Add as a to-do: what Compass writes is kept to the
    // person's own tracking, which tests leave alone, so it's written here as that does.
    let id = format!("brief-{}", rec.id);
    cellix_review::todos::add_as(
        &root,
        &id,
        cellix_review::todos::New {
            text: &rec.title,
            source: "compass-brief",
            ..Default::default()
        },
    )
    .unwrap();
    app.todos.reload(&root);
    if state_window {
        let (_, title) = place(&grid, &rec.title, false);
        let y = (title..grid.height())
            .find(|y| grid.row_text(*y).contains("Give to Codex"))
            .unwrap();
        let row = grid.row_text(y);
        let x = row[..row.find("Give to Codex").unwrap()].chars().count() as u16;
        click(&mut app, (x + 1, y));
    } else {
        let spots = app.compass_page_spots().0;
        let (give, _) = spots
            .iter()
            .find(|(_, h)| h == &crate::compass_view::Hit::BriefGive(rec.id.clone()))
            .expect("its Give");
        click(&mut app, (give.x + 1, give.y));
    }
    let said = heard(&mut app, &file);
    assert_eq!(app.dock.sessions.len(), 1, "a new Codex");
    assert!(said.contains("Define a measurable outcome"), "{said}");
    let item = cellix_review::todos::list(&root)
        .into_iter()
        .find(|item| item.id == id)
        .expect("the recommendation's to-do");
    assert_eq!(item.state, cellix_review::todos::State::Doing);
    assert_eq!(item.owner, app.dock.session_label(0));
}

/// Compass draws from what it read, not from its reader (#115 step 5): a replica of what this
/// window's Compass holds, as a server sends it to a state window, draws the sidebar, a
/// research project's page and All projects cell for cell as the window's own Compass does.
#[test]
fn compass_draws_a_replica_of_what_it_read_as_it_draws_itself() {
    check_compass_draws_a_replica_of_what_it_read_as_it_draws_itself(false);
}

#[test]
fn state_compass_draws_a_replica_of_what_it_read_as_it_draws_itself() {
    check_compass_draws_a_replica_of_what_it_read_as_it_draws_itself(true);
}

fn check_compass_draws_a_replica_of_what_it_read_as_it_draws_itself(state_window: bool) {
    use cellix_components::compass::Source;
    use cellix_render::Rect;

    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    if state_window {
        app.route.set(true);
    }
    track_research(&mut app);
    open_research(&mut app);
    let root = app.workspace.root().to_path_buf();
    let page = if state_window {
        state::page(&app)
    } else {
        app.compass_page.clone().expect("the research page is open")
    };
    let replica = app.compass.replica(&[root.as_path()]);
    let surfaces = |source: &dyn Source| {
        let look = (None, &app.view.theme, &*app.view.measure);
        let blank = || Grid::new(170, 70, app.background());
        let mut side = blank();
        crate::compass_view::side(
            Some(&mut side),
            Rect::new(0, 0, 44, 70),
            (source, &root, &app.compass_side),
            look,
        );
        let mut whole = blank();
        crate::compass_view::page(
            Some(&mut whole),
            Rect::new(0, 0, 170, 70),
            (source, &page, &root, false),
            look,
        );
        let mut all = blank();
        let around = crate::compass_view::Around {
            here: &root,
            known: 1,
            preview: None,
            untracked: &[],
        };
        crate::compass_view::all(
            Some(&mut all),
            Rect::new(0, 0, 120, 70),
            (source, &page, &around),
            look,
        );
        [side, whole, all]
    };
    if state_window {
        // The same unwrapped reading is laid out at each width, including
        // controls that wrap or move below the fold on a narrow page.
        for width in [40, 88] {
            let draw = |source: &dyn Source| {
                let area = Rect::new(0, 0, width, 70);
                let mut grid = Grid::new(width, 70, app.background());
                let (hits, rows) = crate::compass_view::page(
                    Some(&mut grid),
                    area,
                    (source, &page, &root, false),
                    (None, &app.view.theme, &*app.view.measure),
                );
                (grid, hits, rows)
            };
            assert!(
                draw(&app.compass) == draw(&replica),
                "different page at {width} columns"
            );
        }
    }
    let own = surfaces(&app.compass);
    for (grid, words) in own
        .iter()
        .zip(["THIS PROJECT", "Table 1 · Results", "WHERE EACH ONE IS"])
    {
        assert!(
            grid.text().contains(words),
            "{words:?} missing:\n{}",
            grid.text()
        );
    }
    let sent = surfaces(&replica);
    for (own, sent) in own.iter().zip(&sent) {
        assert!(
            own == sent,
            "the replica draws:\n{}\nthe window:\n{}",
            sent.text(),
            own.text()
        );
    }
}

/// The ui-expert's review of the state route's Compass (scene 340), which drew it as this
/// item is drawn: lit, while All projects shows, its fill was all but the status row's own
/// in the light theme, and it was sized wider than it holds, 10 px before its mark and 54
/// after its words. Lit, it stands off the row in both themes, and the chip keeps the air
/// rule's 8 px each side of its ink, a pixel or two either way for a letter's bearing. Its
/// review of that fix found the bell's and Workspaces' lit chips 39 px tall with 13 or 14 px
/// of air where Compass's was 42 with 8, and the items 38 to 58 px apart: every lit chip is
/// one height with that air now, and each item's ink is `STATUS_ITEM_GAP` from the next's,
/// twice that across the line before the power mark.
#[test]
fn the_bar_items_lit_chip_shows_and_fits_what_it_holds() {
    use cellix_render::{Bounds, Paint, RegionKind, Rgb};
    use cellix_render::{Rasterizer, SoftwareRasterizer};
    use std::rc::Rc;
    const CELL: (usize, usize) = (16, 50);
    let unit = cellix_render::UNIT as f32;
    let px = |v: i32| v as f32 / unit * CELL.0 as f32;
    for light in [false, true] {
        let mut heights = Vec::new();
        for (press_on, label) in [
            ("1 needs you", "Compass"),
            ("◬", "Notifications"),
            ("⊞", "Workspaces"),
        ] {
            let (_dir, mut spaces) = tracked_window((160, 44));
            spaces.app_mut().view.theme = crate::theme::Theme::named(light.then_some("light"));
            let grid = window_screen(&spaces);
            press(&mut spaces, place(&grid, press_on, true));
            assert!(spaces.layer.is_some(), "{label} opened");
            spaces.app_mut().set_measure(Rc::new(
                cellix_render::FontMeasure::new(CELL.0, CELL.1).with_type_row(36),
            ));
            let y = spaces.app().size().1 - 1;
            // The foot as the window draws it under the layer, which tells it what shows.
            window_screen(&spaces);
            let (w, h) = spaces.app().size();
            let mut grid = Grid::new(w, h, spaces.app().background());
            spaces.app().draw_foot(&mut grid);
            let theme = spaces.app().view.theme;
            let region = (grid.regions().iter())
                .find(|r| r.kind == RegionKind::StatusItem && r.label.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("{label} is a status item"));
            let fill = grid.paint[region.paint.0 as usize..region.paint.1 as usize]
                .iter()
                .find_map(|p| match p {
                    Paint::Panel { fill, .. } => *fill,
                    _ => None,
                })
                .unwrap_or_else(|| panic!("lit, {label} has a chip"));
            let stands = crate::theme::contrast(fill, theme.status.bg);
            assert!(
                stands >= crate::theme::STATUS_LIT,
                "light {light}: {label}'s lit chip is {stands:.2} to 1 off the row"
            );
            heights.push((label, region.bounds.h));

            let Bounds { x, w, .. } = region.bounds;
            let (left, right) = (px(x), px(x + w));
            let mut raster = SoftwareRasterizer::new(CELL.0, CELL.1)
                .unwrap()
                .with_type_row(36);
            let image = raster.row(&grid, y);
            let pixel = |x: usize, y: usize| {
                let i = (y * image.width + x) * 3;
                Rgb(image.rgb[i], image.rgb[i + 1], image.rgb[i + 2])
            };
            let inked = |x: usize| {
                (0..image.height).any(|y| {
                    let Rgb(r, g, b) = pixel(x, y);
                    [theme.status.bg, fill].iter().all(|Rgb(gr, gg, gb)| {
                        r.abs_diff(*gr).max(g.abs_diff(*gg)).max(b.abs_diff(*gb)) > 60
                    })
                })
            };
            let columns: Vec<usize> = (left as usize..right as usize)
                .filter(|x| inked(*x))
                .collect();
            let (ink_left, ink_right) = (columns[0] as f32, *columns.last().unwrap() as f32 + 1.0);
            let (before, after) = (ink_left - left, right - ink_right);
            assert!(
                (6.0..=10.0).contains(&before) && (6.0..=10.0).contains(&after),
                "light {light}: {label}: {before} px before its ink, {after} px after it"
            );

            // The items' ink, each a run with less than 25 px of the row between its parts,
            // the line before the power mark too thin to count.
            if label != "Compass" {
                continue;
            }
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for x in (0..image.width).filter(|x| inked(*x)) {
                match runs.last_mut() {
                    Some((_, end)) if x - *end <= 25 => *end = x,
                    _ => runs.push((x, x)),
                }
            }
            runs.retain(|(from, to)| to - from >= 3);
            let items = &runs[runs.len() - 5..];
            let gaps: Vec<usize> = items.windows(2).map(|p| p[1].0 - p[0].1 - 1).collect();
            let gap = crate::measures::STATUS_ITEM_GAP as usize;
            // Across the line, the gap either side and the line's own 2 px.
            let wanted = [gap, gap, gap, 2 * gap + 2];
            assert!(
                gaps.iter()
                    .zip(wanted)
                    .all(|(got, want)| got.abs_diff(want) <= 3),
                "light {light}: Workspaces, Compass, the bell, Settings and the power mark \
                 stand {gaps:?} px apart, ink to ink, where {wanted:?} is wanted"
            );
        }
        assert!(
            heights.iter().all(|(_, h)| *h == heights[0].1),
            "light {light}: one height for every lit chip: {heights:?}"
        );
    }
}

/// The ui-expert's review of the bar's one gap: the machine's name stood 41 to 47 px from
/// the Workspaces button, where the items stood 40 apart, because the window ended it on a
/// cell before the first item's. In a window with its workspace here, it ends where the
/// items' placement says the words do, `STATUS_ITEM_GAP` before the first item's ink, with a
/// file's details before it or Compass lit. (Over a server the window has the items' cells
/// only, and the name still ends on a cell: wire 1.40 sends where, in 0.40.)
#[test]
fn the_machines_name_ends_one_gap_before_the_bars_items() {
    use cellix_render::{Font, Paint};
    use std::rc::Rc;
    for lit in [false, true] {
        let (dir, mut spaces) = tracked_window((160, 44));
        if lit {
            let grid = window_screen(&spaces);
            press(&mut spaces, place(&grid, "1 needs you", true));
        } else {
            let file = dir.path().join("notes.rs");
            std::fs::write(&file, "fn main() {}\n").unwrap();
            spaces.app_mut().open(&file).unwrap();
        }
        spaces.app_mut().set_measure(Rc::new(
            cellix_render::FontMeasure::new(16, 50).with_type_row(36),
        ));
        window_screen(&spaces);
        let grid = window_screen(&spaces);
        let app = spaces.app();
        let measure = app.view.measure.as_ref();
        let font = Font {
            size: 90,
            ..Font::default()
        };
        let unit = cellix_render::UNIT as f32;
        let ends = (grid.paint.iter())
            .find_map(|p| match p {
                Paint::Text { x, text, .. } if text == "dev-box" => {
                    Some(*x as f32 / unit + measure.width(text, font))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("lit {lit}: the machine's name:\n{}", grid.text()));
        let end = app.end_items().expect("placed by pixels");
        let (first, _) = end.workspaces.expect("the Workspaces button first");
        let air = crate::measures::columns(crate::measures::LINE_AIR, measure).unwrap();
        let gap = crate::measures::columns(crate::measures::STATUS_ITEM_GAP, measure).unwrap();
        assert!(
            (ends - end.words_end).abs() < 0.02,
            "lit {lit}: the name ends at {ends}, the words' end is {}",
            end.words_end
        );
        assert!(
            (first + air - gap - ends).abs() < 0.02,
            "lit {lit}: the name ends {} columns before the button's ink, a gap is {gap}",
            first + air - ends
        );
    }
}
