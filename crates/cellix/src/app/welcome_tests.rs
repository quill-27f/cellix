//! The first run shows what makes Cellix different: the welcome page's walkthrough has a
//! button for each step, agents found on the machine start in one press, and an empty
//! folder's sidebar says what to press next. The walkthrough repeats none of Start's rows,
//! greys what's done with a ✓, and stands beside Start where there's room, as VS Code's
//! Walkthroughs do.

use cellix_input::{Event, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint, Rgb};

use super::App;

fn empty_app() -> (tempfile::TempDir, App) {
    sized_app((150, 44))
}

fn sized_app(size: (u16, u16)) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(dir.path().to_path_buf(), size);
    (dir, app)
}

fn press(app: &mut App, x: u16, y: u16) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// The row of the walkthrough whose words hold `words`, and where to press it.
fn walk_row(app: &App, words: &str) -> (u16, u16) {
    let walk = app.welcome_walk();
    let row = walk
        .iter()
        .find(|row| row.words.contains(words))
        .unwrap_or_else(|| panic!("{words}: not in the walkthrough"));
    (row.span.0 + 3, row.y)
}

/// Where the painted words starting `words` begin, and their colour.
fn painted(grid: &Grid, words: &str) -> (i32, Rgb) {
    (0..grid.height())
        .flat_map(|y| grid.paint_on_row(y))
        .find_map(|paint| match paint {
            Paint::Text { x, text, color, .. } if text.starts_with(words) => Some((*x, *color)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{words}: not painted"))
}

#[test]
fn the_welcome_walkthrough_has_a_button_for_each_step_and_they_work() {
    let (_dir, mut app) = empty_app();
    app.agents.pretend_installed(&["claude"]);
    let text = screen(&app).text();
    for step in [
        "GET STARTED",
        "Work with an agent on your files",
        "Comment on what you select",
        "Set up a harness",
        "Track this project in Compass",
        "Read the Getting Started guide",
    ] {
        assert!(text.contains(step), "{step}: {text}");
    }
    let (x, y) = walk_row(&app, "Set up a harness");
    press(&mut app, x, y);
    assert!(
        app.setup_page.is_some(),
        "the harness step opens the Project setup page"
    );
}

#[test]
fn the_compass_step_opens_compass_and_the_agents_step_opens_the_pane() {
    let (_dir, mut app) = empty_app();
    app.agents.pretend_installed(&["claude"]);
    let (x, y) = walk_row(&app, "Work with an agent");
    press(&mut app, x, y);
    assert!(app.dock.open, "the agent step opens the pane");
    let (_dir, mut app) = empty_app();
    let (x, y) = walk_row(&app, "Compass");
    press(&mut app, x, y);
    assert!(
        app.compass_page.is_some() || app.view.sidebar_view == super::SidebarView::Compass,
        "the Compass step shows Compass"
    );
}

#[test]
fn an_agent_found_on_the_machine_gets_a_row_that_starts_it() {
    let (_dir, mut app) = empty_app();
    assert!(
        !screen(&app).text().contains("Start Claude Code"),
        "nothing found, nothing offered"
    );
    app.agents.pretend_installed(&["claude", "codex"]);
    let text = screen(&app).text();
    assert!(text.contains("Start Claude Code"), "{text}");
    assert!(text.contains("Start Codex"), "{text}");
}

/// What the review of 0.36.0 found: Start had Getting Started and the walkthrough under it
/// had Open a folder and Start an agent again as its first steps, and steps done still read
/// as to do. A walkthrough step now never repeats a row of Start, the guide is its last row,
/// and a done step is greyed with a ✓ in place of its number.
#[test]
fn the_walkthrough_repeats_no_start_row_and_greys_the_steps_done() {
    let (dir, mut app) = empty_app();
    let start: Vec<&str> = app.welcome_rows().iter().map(|row| row.1).collect();
    assert!(!start.contains(&"Getting Started"), "{start:?}");
    let walk = app.welcome_walk();
    let words: Vec<&str> = walk.iter().map(|row| row.words.as_str()).collect();
    assert!(
        !words.iter().any(|w| w.contains("Open a folder")),
        "{words:?}"
    );
    // Nothing found and nothing running: Start's Start an Agent is the whole of that step.
    assert!(
        !words.iter().any(|w| w.contains("with an agent")),
        "{words:?}"
    );
    assert_eq!(
        words.last(),
        Some(&"Read the Getting Started guide"),
        "the guide Start had stays a press away, closing the walkthrough"
    );
    let marks: Vec<_> = walk.iter().filter_map(|row| row.mark.as_deref()).collect();
    assert_eq!(marks, ["1", "2", "3"], "{words:?}");

    let grid = screen(&app);
    let (_, to_do) = painted(&grid, "Comment on what you select");
    app.agents.harness = Some(crate::agents::Harness {
        workflow: None,
        paused: false,
        lead: None,
        revision: "0123456789abcdef0123".to_string(),
    });
    app.add_comment("notes.md".to_string(), 1, "Say why".to_string());
    let walk = app.welcome_walk();
    let mark = |words: &str| {
        let row = walk.iter().find(|row| row.words.contains(words)).unwrap();
        row.mark.clone().unwrap_or_default()
    };
    assert_eq!(mark("Comment on what you select"), "✓");
    assert_eq!(mark("Set up a harness"), "✓");
    assert_eq!(
        mark("Track this project"),
        "3",
        "still to do, still numbered"
    );
    let grid = screen(&app);
    let (_, done) = painted(&grid, "Comment on what you select");
    let (_, still) = painted(&grid, "Track this project");
    assert_ne!(done, to_do, "a done step is greyed");
    assert_eq!(still, to_do, "one still to do keeps the colour of a press");
    assert_eq!(
        done, app.view.theme.gutter.fg,
        "greyed as the page's quiet words are"
    );
    let (_, guide) = painted(&grid, "Read the Getting Started guide");
    assert_eq!(
        guide, app.view.theme.gutter.fg,
        "closing it quietly, as More… closes Recent"
    );

    app.built_folder = dir.path().join("figures");
    let (x, y) = walk_row(&app, "Getting Started guide");
    press(&mut app, x, y);
    assert!(
        app.editors.first().is_some_and(|e| e.rendered),
        "the guide opens as a page"
    );
}

/// With room, the walkthrough stands to the right of Start, level with it, as VS Code's
/// Walkthroughs do; without, it stands under Start. Either way the words of every step start
/// in one place whatever the number's width, and the agents' rows under a step start there
/// too: they were 6 px further in, and a 1 is narrower than a 4.
#[test]
fn the_walkthrough_stands_beside_start_with_room_and_its_words_line_up() {
    let (_dir, mut app) = sized_app((220, 50));
    app.agents.pretend_installed(&["claude", "codex"]);
    let start = app.welcome_box();
    let rows = app.welcome_rows();
    let walk = app.welcome_walk();
    let top = walk.first().unwrap();
    assert!(top.span.0 >= start.right(), "beside Start: {:?}", top.span);
    assert_eq!(top.y, rows[0].0, "level with Start's first row");
    let grid = screen(&app);
    assert!(
        grid.row_text(rows[0].0 - 1).contains("GET STARTED"),
        "its heading on Start's heading's row"
    );
    let (agent, _) = painted(&grid, "Work with an agent");
    let (claude, _) = painted(&grid, "Start Claude Code");
    let (codex, _) = painted(&grid, "Start Codex");
    let (comment, _) = painted(&grid, "Comment on what you select");
    let (compass, _) = painted(&grid, "Track this project");
    assert_eq!(agent, comment);
    assert_eq!(agent, compass, "a 4 as wide as a 1");
    // An agent's row has its mark where the step's words start, and its words two cells
    // further: under the step, and one with the other agents' rows.
    assert_eq!(claude, agent + cellix_render::units(2.0), "under the step");
    assert_eq!(claude, codex);
    // The page's two columns are as wide, and stand centred together in the window's page.
    assert_eq!(
        start.w,
        top.span.1 - top.span.0,
        "Start as wide as the column beside"
    );
    let main = app.main_area();
    let (over, under) = (start.x - main.x, main.right() - top.span.1);
    assert!(over.abs_diff(under) <= 1, "centred: {over} and {under}");
    // And a little over the middle, from the page's own height: at a quarter down, the
    // shorter page left twice the room under it as over it.
    let foot = walk.last().unwrap().y.max(rows.last().unwrap().0);
    let (above, below) = (app.welcome_top() - main.y, main.bottom() - 1 - foot);
    assert!(
        above < below && below * 2 < above * 3,
        "{above} over, {below} under"
    );

    let (_dir, app) = sized_app((100, 50));
    let start = app.welcome_box();
    let last = app.welcome_rows().last().unwrap().0;
    let top = app.welcome_walk().first().unwrap().y;
    assert!(top > last, "under Start where there's no room beside it");
    assert_eq!(
        app.welcome_walk()[0].span.0,
        start.x,
        "in Start's own column"
    );
}

#[test]
fn an_empty_folders_sidebar_says_what_to_press_next() {
    let (_dir, mut app) = empty_app();
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("This folder is empty."), "{text}");
    // The sidebar's own rows: the first 60 columns, where the page's rows aren't.
    let side = |y: u16| grid.row_text(y).chars().take(60).collect::<String>();
    assert!(
        (0..grid.height()).any(|y| side(y).contains("New Document") && side(y).contains("Ctrl+N")),
        "a row to start a document with its key: {text}"
    );
    let y_agent = (0..grid.height())
        .find(|y| side(*y).contains("Start an Agent"))
        .expect("a row to start an agent");
    press(&mut app, 4, y_agent);
    assert!(app.dock.open, "the row starts what it says");
}

#[test]
fn the_welcome_page_and_explorer_share_the_windows_custom_shortcuts() {
    let (_dir, mut app) = empty_app();
    app.use_keyboard(cellix_wire::Keyboard {
        mac: true,
        keybindings: [
            ("File: New Document".into(), vec!["Ctrl+K".into()]),
            ("Comments: Add Comment".into(), Vec::new()),
        ]
        .into(),
        ..Default::default()
    });
    let text = screen(&app).text();
    assert_eq!(text.matches("Cmd+K").count(), 2, "{text}");
    assert!(
        !text.contains("Ctrl+N") && !text.contains("Alt+C"),
        "{text}"
    );
    assert!(text.contains("Cmd+P"), "{text}");
}
