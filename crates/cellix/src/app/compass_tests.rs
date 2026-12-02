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

fn foot(grid: &Grid) -> String {
    grid.row_text(grid.height() - 1)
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
    assert!(app.sidebar_view == SidebarView::Compass);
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
        "All projects",
        "RECENT",
        "Use SQLite.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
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
/// All projects as a tab: what changed since they last looked, and a row for the project
/// with its status, where it stands and what needs it. A second press keeps the one page.
/// Narrow, the item is its mark and the count.
#[test]
fn the_bar_item_counts_what_needs_you_and_opens_all_projects() {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut app = App::new(dir.path().to_path_buf(), (160, 44));
    app.run(Command::CompassTrack);
    let grid = until(&mut app, "counted what needs you", |t| {
        t.contains("1 needs you")
    });
    let row = foot(&grid);
    assert!(
        row.contains("Compass") && row.contains("1 needs you"),
        "{row}"
    );
    let (bell, _) = app.status_bell().unwrap();
    let (_, end) = app.status_compass().unwrap();
    assert!(end < bell, "before the bell: {end} {bell}");

    click(&mut app, place(&grid, "1 needs you", true));
    assert!(app.compass_page.is_some(), "the page opened");
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "All projects",
        "1 tracked · Manage",
        "SINCE YOU LAST LOOKED",
        "WHERE EACH ONE IS",
        "Today",
        "Needs you",
        "Fix the sync retry loop.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Its tab, in the row the files' tabs have.
    assert!(grid.row_text(0).contains("Compass"), "{}", grid.row_text(0));
    // Pressed again, it's the same page, still open.
    let grid = screen(&app);
    click(&mut app, place(&grid, "1 needs you", true));
    assert!(
        app.compass_page
            .as_ref()
            .is_some_and(|p| p.project.is_none())
    );

    // Narrow, the item keeps its mark and the count.
    app.handle(Event::Resize(80, 30));
    let grid = screen(&app);
    let row = foot(&grid);
    assert!(row.contains('1') && !row.contains("needs you"), "{row}");
    assert!(app.status_compass().is_some());
}

/// A press on a project's row opens its page: its header, the view switch and the map, with
/// the newest thing that waits on the person in detail. A press on another mark shows that
/// one, in three layers, and its evidence once asked for.
#[test]
fn a_project_row_opens_its_map_and_a_mark_shows_its_detail() {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut app = App::new(dir.path().to_path_buf(), (170, 50));
    app.run(Command::CompassTrack);
    until(&mut app, "read the project", |t| t.contains("1 needs you"));
    app.run(Command::CompassAllProjects);
    let grid = screen(&app);
    click(&mut app, place(&grid, "Fix the sync retry loop.", true));
    let grid = until(&mut app, "opened the project", |t| {
        t.contains("← All projects")
    });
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
    let (x, y) = (0..grid.height())
        .rev()
        .find_map(|y| {
            let row = grid.row_text(y);
            row.find("Research ")
                .filter(|_| row.contains("runs"))
                .map(|at| (row[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("no Research link:\n{}", grid.text()));
    click(app, (x, y));
    screen(app)
}

/// Only a research project has the Research view, as a tab on its page and a row under
/// This project; a product has neither.
#[test]
fn only_a_research_project_has_a_research_view() {
    let dir = research_project();
    let mut app = App::new(dir.path().to_path_buf(), (170, 70));
    let grid = track_research(&mut app);
    assert!(grid.text().contains("2 of 3 runs"), "{}", grid.text());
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
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut app = App::new(dir.path().to_path_buf(), (170, 50));
    app.run(Command::CompassTrack);
    until(&mut app, "read the project", |t| t.contains("1 needs you"));
    app.run(Command::CompassAllProjects);
    let text = screen(&app).text();
    assert!(
        text.contains("Product · 1 release · 2 decisions and changes · 1 not confirmed"),
        "{text}"
    );
}
