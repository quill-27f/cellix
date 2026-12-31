//! The To-dos view in the sidebar: what is left in the workspace, in progress first, then to
//! do, then done, and who owns each row. Driven through the app and read off the drawn grid.

use std::fs;
use std::rc::Rc;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent};
use cellix_render::{FontMeasure, Grid, Icon, Paint, Piece};
use cellix_review::todos::{self, State};
use tempfile::TempDir;

use super::{App, Overlay, SidebarView};

/// A workspace with a parent and three children, one of them done; an agent's item under
/// way with its active form; one open item another agent owns; and two finished.
fn seeded() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("alpha.txt"), "first line\n").unwrap();
    let parent = todos::add(root, "Fix the order", "you", "you", None, "").unwrap();
    let read = todos::add(root, "Read the sort", "you", "you", Some(&parent), "").unwrap();
    todos::set(root, &read, State::Done).unwrap();
    todos::add(root, "Swap the lists", "you", "you", Some(&parent), "").unwrap();
    todos::add(root, "Run the tests", "you", "you", Some(&parent), "").unwrap();
    let tour = todos::add(
        root,
        "Run the tour",
        "Claude Code",
        "claude:s1",
        None,
        "Running the tour",
    )
    .unwrap();
    todos::set(root, &tour, State::Doing).unwrap();
    todos::add(root, "Add export button", "Codex", "codex:s2", None, "").unwrap();
    let old = todos::add(root, "Read old tests", "you", "you", None, "").unwrap();
    todos::set(root, &old, State::Done).unwrap();
    let ask = todos::add(
        root,
        "Ask about the sort",
        "Claude Code",
        "claude:s1",
        None,
        "",
    )
    .unwrap();
    todos::set(root, &ask, State::Done).unwrap();
    // Wide enough for the sidebar's full width, so its rows are not cut for room.
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    (dir, app)
}

impl App {
    fn test_todo_form(&self) -> Option<super::todos_form::TodoForm> {
        self.route
            .window(|w| w.todo_form().cloned())
            .unwrap_or_else(|| match &self.view.overlay {
                Overlay::TodoForm(form) => Some(form.clone()),
                _ => None,
            })
    }

    fn todo_message(&self) -> String {
        self.route
            .window(|w| w.said.clone().unwrap_or_default())
            .unwrap_or_else(|| self.message.borrow().clone())
    }

    fn todo_test_area(&self) -> cellix_render::Rect {
        // The frame rail and the state explorer have different origins.
        self.route
            .window(|w| w.layout().tree)
            .unwrap_or_else(|| self.sidebar_area())
            .expect("To-dos sidebar")
    }
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// The first row holding `words`, with the grid it is on when it is not.
fn row_of(grid: &Grid, words: &str) -> u16 {
    (0..grid.height())
        .find(|y| grid.row_text(*y).contains(words))
        .unwrap_or_else(|| panic!("{words:?} isn't drawn:\n{}", grid.text()))
}

/// The column where `glyph` stands on `row`, within the sidebar's `area`. Read off the
/// cells, not the row's text, whose leading marks take more than one byte each.
fn column_of(grid: &Grid, area: cellix_render::Rect, row: u16, glyph: &str) -> Option<u16> {
    (area.x..area.right()).find(|x| grid.cell(*x, row).symbol == glyph)
}

fn mouse(kind: cellix_input::MouseKind, x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: x as f32 + 0.5,
        fine_y: y as f32 + 0.5,
        mods: Mods::default(),
    })
}

fn click(app: &mut App, x: u16, y: u16) {
    app.handle(mouse(cellix_input::MouseKind::Left, x, y));
    app.handle(mouse(cellix_input::MouseKind::Up, x, y));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
}

fn key(app: &mut App, key: Key) {
    app.handle(Event::Key(KeyEvent::plain(key)));
}

fn ctrl_enter(app: &mut App) {
    app.handle(Event::Key(KeyEvent {
        key: Key::Enter,
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
}

#[test]
fn the_sidebar_icons_switch_between_outline_and_tasks_in_a_pixel_window() {
    let (_dir, mut app) = seeded();
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    assert!(screen(&app).text().contains("Run the tests"));
    click(&mut app, 8, 0);
    assert!(screen(&app).text().contains("OUTLINE"));
    click(&mut app, 17, 0);
    assert!(screen(&app).text().contains("Run the tests"));
}

#[test]
fn the_todos_view_lists_what_is_left_by_state_and_who_owns_it() {
    let (dir, mut app) = seeded();
    open_fold(&mut app, "Show 1 done");
    if let Some(shown) = app.route.window(|w| w.todo_view().is_some()) {
        assert!(shown, "the state window shows the To-dos sidebar");
    } else {
        assert!(app.view.sidebar_view == SidebarView::Todos);
        assert!(app.rail_on(Command::ShowTodos));
    }
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "TO-DOS",
        "2 of 5",
        "IN PROGRESS",
        "TO DO",
        "Show 2 done",
        "Fix the order",
        "Hide 1 done",
        "Read the sort",
        "Swap the lists",
        "Run the tests",
        "Run the tour",
        "Running the tour…",
        "Add export button",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Done folds away: its rows are not in the list until the fold is pressed.
    for words in ["Read old tests", "Ask about the"] {
        assert!(
            !text.contains(words),
            "{words:?} shows though the fold is closed:\n{text}"
        );
    }

    // In progress first, then to do, then the fold; a parent's children follow it, what's
    // left of them first and its own fold of finished ones after.
    let order = [
        row_of(&grid, "IN PROGRESS"),
        row_of(&grid, "Fix the order"),
        row_of(&grid, "Swap the lists"),
        row_of(&grid, "Run the tests"),
        row_of(&grid, "Hide 1 done"),
        row_of(&grid, "Read the sort"),
        row_of(&grid, "Run the tour"),
        row_of(&grid, "TO DO"),
        row_of(&grid, "Add export button"),
        row_of(&grid, "Show 2 done"),
    ];
    assert!(
        order.windows(2).all(|pair| pair[0] < pair[1]),
        "the list's order: {order:?}\n{text}"
    );

    // The doing item's active form stands under it, quiet.
    let tour = row_of(&grid, "Run the tour");
    assert!(
        grid.row_text(tour + 1).contains("Running the tour…"),
        "the active form under its item:\n{text}"
    );

    // Every state has a mark: a half box for the parent part-done, boxes, ticks, and the
    // spinner for what's under way.
    let parent = grid.row_text(row_of(&grid, "Fix the order"));
    assert!(parent.contains('◐'), "the parent's half box: {parent:?}");
    assert!(parent.contains("1/3"), "its progress: {parent:?}");
    let read = grid.row_text(row_of(&grid, "Read the sort"));
    assert!(read.contains('☑'), "a child done: {read:?}");
    let swap = grid.row_text(row_of(&grid, "Swap the lists"));
    assert!(swap.contains('☐'), "a child to do: {swap:?}");
    let tour = grid.row_text(tour);
    assert!(
        cellix_render::spinner::FRAMES
            .iter()
            .any(|f| tour.contains(f)),
        "the item under way turns: {tour:?}"
    );

    // Who owns it, marked at the row's end: the agent's mark, and the person's quiet word.
    assert!(grid.row_text(row_of(&grid, "Run the tour")).contains('✻'));
    assert!(
        grid.row_text(row_of(&grid, "Add export button"))
            .contains('⬡'),
        "Codex's mark:\n{}",
        grid.row_text(row_of(&grid, "Add export button"))
    );

    // The fold opens where it stands, and the finished rows come out under it, ticked.
    let fold = row_of(&grid, "Show 2 done");
    let area = app.todo_test_area();
    click(&mut app, area.x + 5, fold);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("Hide 2 done"), "{text}");
    let fold = row_of(&grid, "Hide 2 done");
    let done = [
        row_of(&grid, "Read old tests"),
        row_of(&grid, "Ask about the"),
    ];
    assert!(done[0] > fold && done[1] > fold, "under the fold:\n{text}");
    for at in done {
        let row = grid.row_text(at);
        assert!(row.contains('☑'), "a finished row ticked: {row:?}");
    }

    // The views' rail carries the checklist, not the Task page's checked box.
    let rail = app.activity_area();
    let icon = app.rail_row(5, rail);
    let piece = Piece::decode(&grid.cell(rail.x + 1, icon).symbol);
    assert_eq!(
        piece.map(|piece| piece.icon),
        Some(Icon::ListTodo),
        "the rail's sixth view is To-dos"
    );

    // Where there are pictures, the same list in the same places: marks and owners painted.
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    let grid = screen(&app);
    assert!(
        grid.paint.iter().any(
            |paint| matches!(paint, Paint::Text { text, x, .. } if text == "TO-DOS"
                && *x == cellix_render::units(2.0))
        ),
        "the title two columns in"
    );
    for words in ["Fix the order", "Running the tour…", "1/3"] {
        assert!(
            grid.paint
                .iter()
                .any(|paint| matches!(paint, Paint::Text { text, .. } if text == words)),
            "{words:?} painted:\n{:?}",
            grid.paint
        );
    }
    assert!(
        grid.paint.iter().any(|paint| matches!(
            paint,
            Paint::Icon {
                icon: Icon::Check,
                ..
            }
        )),
        "a tick, painted"
    );
    assert!(
        grid.paint.iter().any(|paint| matches!(
            paint,
            Paint::Icon {
                icon: Icon::AgentClaude,
                ..
            }
        )),
        "Claude's mark, painted"
    );
    assert!(
        grid.paint.iter().any(|paint| matches!(
            paint,
            Paint::Panel {
                border: Some(_),
                ..
            }
        )),
        "a box to tick, outlined"
    );
    assert!(
        grid.paint
            .iter()
            .any(|paint| matches!(paint, Paint::Spinner { .. })),
        "the spinner, painted"
    );
    // The views' icon carries how many are under way.
    assert!(
        grid.paint
            .iter()
            .any(|paint| matches!(paint, Paint::Text { text, y, .. } if text == "1" && *y < 0)),
        "the badge over the To-dos view"
    );

    // The log is read again on the next poll, with no message from anyone.
    todos::add(dir.path(), "A new one", "you", "you", None, "").unwrap();
    assert!(app.poll(), "the log changed, so the view reads it again");
    let grid = screen(&app);
    assert!(grid.text().contains("A new one"), "{}", grid.text());
}

/// A list with a to-do, an item under way, and one finished: enough to tick, unfold and
/// clear.
fn worked() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    todos::add(root, "Write notes", "you", "you", None, "").unwrap();
    let run = todos::add(root, "Run the tests", "you", "you", None, "").unwrap();
    todos::set(root, &run, State::Doing).unwrap();
    let read = todos::add(root, "Read the sort", "you", "you", None, "").unwrap();
    todos::set(root, &read, State::Done).unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    (dir, app)
}

#[test]
fn a_press_marks_a_to_do_done_and_it_stays_done() {
    let (dir, mut app) = worked();
    let grid = screen(&app);
    let text = grid.text();
    for words in ["1 of 3", "Write notes", "Show 1 done"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(
        !text.contains("Read the sort"),
        "done stays folded:\n{text}"
    );

    // The box at the start of a to-do's row ticks it: it goes to done and folds away.
    let area = app.todo_test_area();
    let notes = row_of(&grid, "Write notes");
    click(&mut app, area.x + 2, notes);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("2 of 3"), "{text}");
    assert!(text.contains("Show 2 done"), "{text}");
    assert!(
        !text.contains("Write notes"),
        "ticked, so folded away:\n{text}"
    );

    // A list opened after that reads the same: the tick is in the log, not in this screen.
    let mut again = App::new(dir.path().to_path_buf(), (160, 30));
    again.run(Command::ShowTodos);
    let grid = screen(&again);
    let text = grid.text();
    assert!(
        text.contains("2 of 3") && text.contains("Show 2 done"),
        "{text}"
    );
    assert!(!text.contains("Write notes"), "{text}");

    // The fold shows the finished rows, ticked; a press on a tick puts it back to do.
    let area = again.todo_test_area();
    let fold = row_of(&grid, "Show 2 done");
    click(&mut again, area.x + 5, fold);
    let grid = screen(&again);
    let text = grid.text();
    assert!(
        text.contains("Write notes") && text.contains("Read the sort"),
        "{text}"
    );
    let notes = row_of(&grid, "Write notes");
    assert!(
        grid.row_text(notes).contains('☑'),
        "{}",
        grid.row_text(notes)
    );
    click(&mut again, area.x + 2, notes);
    let grid = screen(&again);
    let text = grid.text();
    assert!(text.contains("1 of 3"), "{text}");
    assert!(text.contains("Write notes"), "back to do:\n{text}");
    assert!(
        grid.row_text(row_of(&grid, "Write notes")).contains('☐'),
        "{}",
        grid.row_text(row_of(&grid, "Write notes"))
    );

    // What is under way goes to done with a press on its mark too.
    let run = row_of(&grid, "Run the tests");
    click(&mut again, area.x + 2, run);
    let grid = screen(&again);
    let text = grid.text();
    assert!(text.contains("2 of 3"), "{text}");
    assert!(
        grid.row_text(row_of(&grid, "Run the tests")).contains('☑'),
        "{}",
        grid.row_text(row_of(&grid, "Run the tests"))
    );

    // Clear done takes the finished rows, and nothing else.
    let clear = row_of(&grid, "Clear");
    click(&mut again, area.right() - 2, clear);
    let grid = screen(&again);
    let text = grid.text();
    assert!(text.contains("0 of 1"), "{text}");
    assert!(text.contains("Write notes"), "{text}");
    for words in ["Run the tests", "Read the sort", "Clear"] {
        assert!(!text.contains(words), "{words:?} stays:\n{text}");
    }

    // And it stays cleared.
    let mut later = App::new(dir.path().to_path_buf(), (160, 30));
    later.run(Command::ShowTodos);
    let grid = screen(&later);
    let text = grid.text();
    assert!(
        text.contains("0 of 1") && text.contains("Write notes"),
        "{text}"
    );
    assert!(
        !text.contains("Run the tests") && !text.contains("Read the sort"),
        "{text}"
    );
}

#[test]
fn a_to_do_opens_in_its_dialog_to_be_added_renamed_and_removed() {
    let (dir, mut app) = worked();
    let area = app.todo_test_area();

    // The add control opens the dialog for a new one; its Add writes what it holds, its
    // title and its description.
    let grid = screen(&app);
    let add = row_of(&grid, "+ Add a To-do");
    click(&mut app, area.x + 5, add);
    let text = screen(&app).text();
    assert!(text.contains("New To-do"), "the dialog opens: {text}");
    typed(&mut app, "Plan the release");
    key(&mut app, Key::Tab);
    typed(&mut app, "Ship it after the tests.");
    ctrl_enter(&mut app);
    let grid = screen(&app);
    let text = grid.text();
    assert!(!text.contains("New To-do"), "saved and closed: {text}");
    assert!(text.contains("Plan the release"), "{text}");
    assert!(text.contains("1 of 4"), "the new to-do counted:\n{text}");
    let saved = todos::list(dir.path());
    let plan = todos::find(&saved, "Plan the release").expect("it's in the log");
    assert_eq!(plan.description, "Ship it after the tests.");
    assert!(!plan.id.is_empty(), "with an id to name it by");

    // A press on the words opens the dialog with the title, its caret at the start; the
    // title is edited there and the description with it.
    let notes = row_of(&grid, "Write notes");
    click(&mut app, area.x + 5, notes);
    let text = screen(&app).text();
    assert!(text.contains("To-do"), "the dialog opens on it: {text}");
    assert!(text.contains("Write notes"), "its title: {text}");
    typed(&mut app, "New ");
    ctrl_enter(&mut app);
    let grid = screen(&app);
    assert!(
        grid.text().contains("New Write notes"),
        "the title renamed: {}",
        grid.text()
    );

    // Escape leaves it as it was.
    let plan = row_of(&grid, "Plan the release");
    click(&mut app, area.x + 5, plan);
    typed(&mut app, " changed");
    key(&mut app, Key::Esc);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("Plan the release"), "{text}");
    assert!(!text.contains("Plan the release changed"), "{text}");

    // The × at the row's end removes it, leaving the rest.
    let notes = row_of(&grid, "New Write notes");
    point_at(&mut app, notes);
    click(&mut app, area.right() - 2, notes);
    let grid = screen(&app);
    let text = grid.text();
    assert!(!text.contains("Write notes"), "removed:\n{text}");
    assert!(text.contains("1 of 3"), "{text}");

    // The log has all of it.
    let mut later = App::new(dir.path().to_path_buf(), (160, 30));
    later.run(Command::ShowTodos);
    let grid = screen(&later);
    let text = grid.text();
    assert!(text.contains("Plan the release"), "{text}");
    assert!(!text.contains("Write notes"), "{text}");
    assert!(text.contains("1 of 3"), "{text}");
}

/// The dialog shows the whole title, which the sidebar's row cuts short, the to-do's number,
/// and its description; the toolbar along the description's box writes Markdown on what's
/// selected (the row of mark chips under the box until the toolbar came into it).
#[test]
fn a_to_do_dialog_shows_its_long_title_its_id_and_its_marks() {
    let dir = tempfile::tempdir().unwrap();
    let long = "Fix the refund path so an unpaid order can't be refunded twice by the retry";
    let id = todos::add(dir.path(), long, "you", "you", None, "").unwrap();
    todos::describe(dir.path(), &id, "The state stays Paid when the retry runs.").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let grid = screen(&app);
    // The row cuts it short; the dialog doesn't.
    assert!(!grid.text().contains(long), "the row is too narrow for it");
    let row = row_of(&grid, "Fix the refund");
    click(&mut app, area.x + 5, row);
    let text = screen(&app).text();
    // To "by the", where the field ends: its 70th letter is the space after, which the
    // screen's text kept only while the welcome page's words showed past the dialog's edge.
    assert!(
        text.contains(&long[..69]),
        "the dialog shows far more of it: {text}"
    );
    assert!(
        text.contains("The state stays Paid"),
        "its description: {text}"
    );
    // Its number, where the header showed its id's first letters until numbers came.
    assert!(text.contains("you · #1"), "its number: {text}");
    assert!(
        !text.contains(&format!("#{}", todos::short(&id))),
        "not its id: {text}"
    );
    // Select the description's words and make them bold with the toolbar's Bold.
    let bold = match &app.test_todo_form() {
        Some(form) => {
            let row = app.todo_form_toolbar(form);
            let bold = crate::toolbar::layout(row, crate::toolbar::Bar::Description)
                .into_iter()
                .find(|button| button.name == "Bold")
                .expect("Bold on the bar");
            cellix_render::Rect::new(bold.x, row.y, bold.width, 1)
        }
        _ => panic!("the dialog"),
    };
    // A press in the description takes the keyboard there; Ctrl+A selects its words.
    let grid = screen(&app);
    let line = row_of(&grid, "The state stays Paid");
    let x = grid.row_text(line).find("The state").expect("its words") as u16;
    click(&mut app, x + 1, line);
    app.handle(Event::Key(KeyEvent {
        key: Key::Char('a'),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
    click(&mut app, bold.x + 1, bold.y);
    let Some(form) = &app.test_todo_form() else {
        panic!("the dialog stays");
    };
    assert_eq!(
        form.description.text(),
        "**The state stays Paid when the retry runs.**",
        "the mark went round the selection"
    );
    ctrl_enter(&mut app);
    let saved = todos::list(dir.path());
    let item = todos::find(&saved, long).expect("it's in the log");
    assert_eq!(
        item.description,
        "**The state stays Paid when the retry runs.**"
    );
}

/// A parent with two children, one of them done.
fn parented() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = todos::add(root, "Ship the release", "you", "you", None, "").unwrap();
    let notes = todos::add(root, "Write the notes", "you", "you", Some(&parent), "").unwrap();
    todos::set(root, &notes, State::Done).unwrap();
    todos::add(root, "Run the checks", "you", "you", Some(&parent), "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    (dir, app)
}

#[test]
fn a_parent_is_done_only_when_all_its_children_are() {
    let (dir, mut app) = parented();
    // Its finished sub-task under its own fold, opened as the person left it.
    let ship = todos::find(&todos::list(dir.path()), "Ship the release")
        .unwrap()
        .id
        .clone();
    if app.route.enabled() {
        open_fold(&mut app, "Show 1 done");
    } else {
        app.todos.children_done_open.insert(ship);
    }
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        text.contains("Ship the release") && text.contains("0 of 1"),
        "{text}"
    );
    let parent = row_of(&grid, "Ship the release");
    assert!(
        grid.row_text(parent).contains('◐'),
        "the parent part done: {}",
        grid.row_text(parent)
    );
    assert!(
        grid.row_text(parent).contains("1/2"),
        "{}",
        grid.row_text(parent)
    );
    assert!(
        grid.row_text(row_of(&grid, "Write the notes"))
            .contains('☑'),
        "{}",
        grid.row_text(row_of(&grid, "Write the notes"))
    );
    assert!(
        grid.row_text(row_of(&grid, "Run the checks")).contains('☐'),
        "{}",
        grid.row_text(row_of(&grid, "Run the checks"))
    );

    // The chevron stands beside the progress at the row's end, and folds the children away
    // and brings them back where it stands.
    let area = app.todo_test_area();
    let chevron = column_of(&grid, area, parent, "▾").expect("the fold mark");
    click(&mut app, chevron, parent);
    let grid = screen(&app);
    assert!(
        !grid.text().contains("Write the notes"),
        "folded:\n{}",
        grid.text()
    );
    assert!(grid.text().contains("Ship the release"), "{}", grid.text());
    let back = row_of(&grid, "Ship the release");
    let turned = column_of(&grid, area, back, "▸").expect("turned right");
    click(&mut app, turned, back);
    let grid = screen(&app);
    assert!(grid.text().contains("Write the notes"), "{}", grid.text());

    // The box groups: every child done makes the parent done, so it folds away.
    click(&mut app, area.x + 2, row_of(&grid, "Ship the release"));
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("1 of 1"), "{text}");
    assert!(text.contains("Show 1 done"), "{text}");
    let fold = row_of(&grid, "Show 1 done");
    click(&mut app, area.x + 5, fold);
    let grid = screen(&app);
    let parent = row_of(&grid, "Ship the release");
    assert!(
        grid.row_text(parent).contains('☑'),
        "the parent ticked: {}",
        grid.row_text(parent)
    );
    assert!(
        grid.row_text(parent).contains("2/2"),
        "{}",
        grid.row_text(parent)
    );
    assert!(
        grid.row_text(row_of(&grid, "Write the notes"))
            .contains('☑'),
        "{}",
        grid.row_text(row_of(&grid, "Write the notes"))
    );

    // A second press makes the whole group to do again, and the parent is not done.
    click(&mut app, area.x + 2, parent);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("0 of 1"), "{text}");
    assert!(
        grid.row_text(row_of(&grid, "Ship the release"))
            .contains('☐'),
        "{}",
        grid.row_text(row_of(&grid, "Ship the release"))
    );

    // The + under the pointer opens the dialog for a child, under the parent, and the
    // progress follows.
    let parent = row_of(&grid, "Ship the release");
    // On cells the + stands in the owner's place, three columns in from the row's end, drawn
    // under the pointer.
    point_at(&mut app, parent);
    click(&mut app, area.right() - 4, parent);
    assert!(
        screen(&app).text().contains("New To-do"),
        "the child's dialog"
    );
    typed(&mut app, "Check the docs");
    ctrl_enter(&mut app);
    // The pointer off the row, where on cells the + and × take the progress's place.
    app.handle(mouse(
        cellix_input::MouseKind::Move,
        area.x + 5,
        area.bottom() - 1,
    ));
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("Check the docs"), "{text}");
    let parent = row_of(&grid, "Ship the release");
    assert!(
        grid.row_text(parent).contains("0/3"),
        "a third child: {}",
        grid.row_text(parent)
    );
    key(&mut app, Key::Esc);

    // The × removes the parent, and its children with it.
    let parent = row_of(&grid, "Ship the release");
    point_at(&mut app, parent);
    click(&mut app, area.right() - 2, parent);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("No to-dos yet."), "{text}");
    assert!(
        !text.contains("Write the notes") && !text.contains("Check the docs"),
        "the children went with it:\n{text}"
    );

    // And the log says the same to the next Cellix.
    let mut later = App::new(dir.path().to_path_buf(), (160, 30));
    later.run(Command::ShowTodos);
    assert!(screen(&later).text().contains("No to-dos yet."));
}

/// A parent's fold mark stands with its progress at the row's end, not one column before
/// its box in the sidebar's left padding: top-level rows start on one column, and a press
/// where the mark is drawn folds the group.
#[test]
fn a_parents_fold_mark_stands_with_its_progress_not_before_the_boxes() {
    for pixels in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let parent = todos::add(root, "Ship the release", "you", "you", None, "").unwrap();
        let notes = todos::add(root, "Write the notes", "you", "you", Some(&parent), "").unwrap();
        todos::set(root, &notes, State::Done).unwrap();
        todos::add(root, "Run the checks", "you", "you", Some(&parent), "").unwrap();
        todos::add(root, "Add export", "you", "you", None, "").unwrap();
        let mut app = App::new(root.to_path_buf(), (160, 30));
        app.run(Command::ShowTodos);
        if pixels {
            app.set_measure(Rc::new(FontMeasure::new(17, 37)));
        }
        let grid = screen(&app);
        let area = app.todo_test_area();
        let parent = row_of(&grid, "Ship the");
        let leaf = row_of(&grid, "Add export");
        // Top-level rows start on one column: the parent's box and a leaf's.
        let box_x = column_of(&grid, area, parent, "◐").expect("the group's box");
        assert_eq!(
            box_x,
            column_of(&grid, area, leaf, "☐").expect("a leaf's box"),
            "the list's one edge ({pixels:?})"
        );
        assert_eq!(box_x, area.x + 2, "on the title's column ({pixels:?})");
        // The mark is right of it, beside the progress it folds.
        let chevron = column_of(&grid, area, parent, "▾").expect("the fold mark");
        assert!(
            chevron > box_x + 1,
            "clear of the left padding ({pixels:?}): {}",
            grid.row_text(parent)
        );
        assert!(
            grid.row_text(parent).contains("▾1/2"),
            "with its progress ({pixels:?}): {}",
            grid.row_text(parent)
        );
        // A press where it's drawn folds the children away, and the mark turns.
        click(&mut app, chevron, parent);
        let folded = screen(&app);
        assert!(
            !folded.text().contains("Write the notes"),
            "folded ({pixels:?}):\n{}",
            folded.text()
        );
        assert!(
            folded.row_text(row_of(&folded, "Ship the")).contains('▸'),
            "the mark turns right ({pixels:?})"
        );
    }
}

/// Claude Code's `TodoWrite`, as its PostToolUse hook sees it, for the project at `root`.
fn todo_write(root: &std::path::Path, session: &str, todos: serde_json::Value) {
    let call = serde_json::json!({
        "cwd": root,
        "session_id": session,
        "tool_name": "TodoWrite",
        "tool_input": {"todos": todos},
    });
    cellix_agent::hook::handle("tool-done", &call.to_string());
}

#[test]
fn claude_codes_to_dos_appear_and_change_as_it_works() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    // A repository's top: where the hook's rule keeps the log with no Cellix serving it.
    std::fs::create_dir(root.join(".git")).unwrap();
    let mut app = App::new(root.clone(), (160, 30));
    app.run(Command::ShowTodos);
    assert!(
        screen(&app).text().contains("No to-dos yet."),
        "{}",
        screen(&app).text()
    );

    // The hook writes the whole list as Claude Code's session's own.
    todo_write(
        &root,
        "s9",
        serde_json::json!([
            {"content": "Read the sort", "status": "completed", "activeForm": "Reading the sort"},
            {"content": "Swap the lists", "status": "in_progress", "activeForm": "Swapping the lists"},
            {"content": "Run the tests", "status": "pending", "activeForm": "Running the tests"},
        ]),
    );
    assert!(app.poll(), "the log changed, so the view reads it again");
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "1 of 3",
        "Swap the lists",
        "Swapping the lists…",
        "Run the tests",
        "Show 1 done",
        "✻",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }

    // The next call completes one and adds one: the rows change as the agent works, and the
    // active form of the one it finished goes.
    todo_write(
        &root,
        "s9",
        serde_json::json!([
            {"content": "Read the sort", "status": "completed", "activeForm": "Reading the sort"},
            {"content": "Swap the lists", "status": "completed", "activeForm": "Swapping the lists"},
            {"content": "Run the tests", "status": "pending", "activeForm": "Running the tests"},
            {"content": "Write the notes", "status": "pending", "activeForm": "Writing the notes"},
        ]),
    );
    assert!(app.poll());
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("2 of 4"), "{text}");
    assert!(text.contains("Show 2 done"), "{text}");
    assert!(text.contains("Write the notes"), "{text}");
    assert!(
        !text.contains("Swapping the lists…"),
        "the finished item's form is gone:\n{text}"
    );
}

#[test]
fn a_drawer_beside_the_pane_is_a_panel_with_an_edge() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (100, 30));
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    screen(&app);
    // List Agents is a palette in a state client. Open an actual side
    // pane there, with Comments standing beside the file and To-dos.
    if app.route.window(|_| ()).is_some() {
        app.run(Command::ShowComments);
    } else {
        app.run(Command::ListAgents);
    }
    app.run(Command::ShowTodos);
    let frame = app
        .route
        .window(|w| w.layout().tree)
        .unwrap_or_else(|| app.sidebar_frame())
        .expect("the drawer");
    let grid = screen(&app);
    let border = app.view.theme.border;
    let edge = cellix_render::units(f32::from(frame.right()));
    if let Some(layout) = app.route.window(|w| w.layout()) {
        // The state client fits all three panes beside one another. The
        // editor's sheet supplies the full-height rule along the sidebar.
        let side = layout.side.expect("a side pane beside the file");
        assert_eq!(frame.right(), layout.tabs.x);
        assert!(side.divider.x > frame.right() && side.body.w > 0);
        assert!(
            grid.paint.iter().any(|paint| matches!(paint,
                Paint::Panel { bounds, border: Some(line), .. }
                if *line == border && bounds.x == edge && bounds.y == 0 &&
                    bounds.h == cellix_render::units(f32::from(layout.status.y)) &&
                    bounds.w == cellix_render::units(f32::from(side.divider.x - frame.right()))
            )),
            "the file sheet runs from the drawer to the pane"
        );
        return;
    }
    assert!(
        grid.paint.iter().any(|paint| matches!(
            paint,
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == border
                && bounds.x == edge
                && bounds.h >= cellix_render::units(20.0)
        )),
        "the drawer's right edge, at {}: {:?}",
        frame.right(),
        grid.paint
    );
}

/// A menu opened on a to-do acts on it by id: an agent removing another above it while the
/// menu is open can't make Remove take the wrong row. Copy ID copies the whole id, and Open
/// To-do opens what the menu was opened on.
#[test]
fn a_to_dos_menu_acts_on_the_id_it_was_opened_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = todos::add(root, "A first", "you", "you", None, "").unwrap();
    let b = todos::add(root, "B second", "you", "you", None, "").unwrap();
    todos::add(root, "C third", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let right = |app: &mut App, y: u16| {
        app.handle(Event::Mouse(MouseEvent {
            kind: cellix_input::MouseKind::Right,
            x: area.x + 5,
            y,
            fine_x: (area.x + 5) as f32 + 0.5,
            fine_y: y as f32 + 0.5,
            mods: Mods::default(),
        }));
    };
    let choose = |app: &mut App, words: &str| {
        let grid = screen(app);
        let (x, y) = (0..grid.height())
            .find_map(|y| {
                let row = grid.row_text(y);
                row.find(words)
                    .map(|i| (row[..i].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("{words:?} isn't drawn:\n{}", grid.text()));
        click(app, x, y);
    };
    // B's menu, open; an agent removes A above it; Remove still takes B.
    let b_row = row_of(&screen(&app), "B second");
    right(&mut app, b_row);
    assert!(
        app.route
            .window(|w| w.menu.is_some())
            .unwrap_or(matches!(app.view.overlay, Overlay::Menu(_))),
        "the menu opens"
    );
    todos::remove(root, &a).unwrap();
    choose(&mut app, "Remove");
    let text = screen(&app).text();
    assert!(!text.contains("B second"), "B went:\n{text}");
    assert!(text.contains("C third"), "C survived:\n{text}");
    // Copy ID copies the whole id, not the four letters the list shows.
    let grid = screen(&app);
    let c_row = row_of(&grid, "C third");
    right(&mut app, c_row);
    choose(&mut app, "Copy ID");
    let c = todos::find(&todos::list(root), "C third")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        app.view.outgoing_clipboard.as_deref(),
        Some(c.as_str()),
        "the whole id"
    );
    // Open To-do opens what it was opened on.
    let grid = screen(&app);
    let c_row = row_of(&grid, "C third");
    right(&mut app, c_row);
    choose(&mut app, "Open To-do");
    assert!(
        app.test_todo_form()
            .is_some_and(|form| form.id.as_deref() == Some(c.as_str())),
        "its dialog"
    );
    let _ = b;
}

/// Saving writes only the fields the person changed: an agent's rename made meanwhile stays
/// when the person edits the description, and the description is written.
#[test]
fn a_save_keeps_a_rename_made_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Fix the sort");
    click(&mut app, area.x + 5, row);
    key(&mut app, Key::Tab);
    typed(&mut app, "The two keys disagree.");
    todos::edit(root, &id, "Fix the sort keys").unwrap();
    ctrl_enter(&mut app);
    let items = todos::list(root);
    let item = todos::find(&items, "Fix the sort keys").expect("the agent's words");
    assert_eq!(item.text, "Fix the sort keys");
    assert_eq!(item.description, "The two keys disagree.");
    // Reopened, both edits are there: the renamed row, and the description in its dialog.
    let mut later = App::new(root.to_path_buf(), (160, 30));
    later.run(Command::ShowTodos);
    let area = later.todo_test_area();
    let row = row_of(&screen(&later), "Fix the sort keys");
    click(&mut later, area.x + 5, row);
    match later.test_todo_form() {
        Some(form) => {
            assert_eq!(form.title.text(), "Fix the sort keys");
            assert_eq!(form.description.text(), "The two keys disagree.");
        }
        _ => panic!("its dialog: {}", screen(&later).text()),
    }
}

/// A change made meanwhile on the field the person also changed is told of before it's
/// overwritten: the first Save keeps the agent's words and says so, and the second keeps
/// the person's.
#[test]
fn a_same_field_change_made_meanwhile_is_told_of() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Fix the sort");
    click(&mut app, area.x + 5, row);
    typed(&mut app, "New ");
    todos::edit(root, &id, "Sorted by the agent").unwrap();
    ctrl_enter(&mut app);
    let text = screen(&app).text();
    assert!(text.contains("changed meanwhile"), "told of it: {text}");
    assert!(
        text.contains("Sorted by the agent"),
        "what it is now: {text}"
    );
    let items = todos::list(root);
    assert!(
        todos::find(&items, "Sorted by the agent").is_some(),
        "the agent's words stood"
    );
    // Pressed again, the person's words are kept.
    ctrl_enter(&mut app);
    let items = todos::list(root);
    assert!(
        items.iter().any(|item| item.text == "New Fix the sort"),
        "{:#?}",
        items.iter().map(|i| &i.text).collect::<Vec<_>>()
    );
}

/// A to-do removed while its dialog is open says so and keeps the words to copy; nothing is
/// written back.
#[test]
fn a_to_do_removed_meanwhile_is_not_written_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Fix the sort");
    click(&mut app, area.x + 5, row);
    typed(&mut app, "Still wanted");
    todos::remove(root, &id).unwrap();
    ctrl_enter(&mut app);
    let text = screen(&app).text();
    assert!(text.contains("removed meanwhile"), "{text}");
    assert!(todos::list(root).is_empty(), "nothing was written");
}

/// A create that fails leaves nothing, so pressing Save again writes exactly one to-do.
#[test]
fn a_failed_create_retried_writes_one_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A file where the log's folder goes, so the write fails.
    fs::write(root.join(".cellix"), "not a folder").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let add = row_of(&screen(&app), "+ Add a To-do");
    click(&mut app, area.x + 5, add);
    typed(&mut app, "Plan the release");
    ctrl_enter(&mut app);
    assert!(
        app.test_todo_form()
            .is_some_and(|form| form.title.text() == "Plan the release"),
        "the dialog stays with what was written"
    );
    assert!(
        screen(&app).text().contains("Could not save"),
        "{}",
        screen(&app).text()
    );
    fs::remove_file(root.join(".cellix")).unwrap();
    ctrl_enter(&mut app);
    let items = todos::list(root);
    assert_eq!(items.len(), 1, "exactly one: {items:#?}");
    assert_eq!(items[0].text, "Plan the release");
}

/// A parent whose children are ticked one by one shows done, and its own box then makes the
/// group to do again: the box, `cellix todo list` and a fresh Cellix agree.
#[test]
fn a_parents_box_agrees_with_its_children_ticked_one_by_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = todos::add(root, "Ship the release", "you", "you", None, "").unwrap();
    todos::add(root, "Write the notes", "you", "you", Some(&parent), "").unwrap();
    todos::add(root, "Run the checks", "you", "you", Some(&parent), "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    // Tick the two children one by one, each by its own box.
    for child in ["Write the notes", "Run the checks"] {
        let row = row_of(&screen(&app), child);
        click(&mut app, area.x + 4, row);
    }
    let text = screen(&app).text();
    assert!(
        text.contains("Show 1 done"),
        "the parent is done now: {text}"
    );
    let items = todos::list(root);
    assert_eq!(
        todos::effective(todos::find(&items, "Ship the release").unwrap(), &items),
        State::Done,
        "the log shows it done"
    );
    // Unfold the done parent, and its box makes the whole group to do again.
    let fold = row_of(&screen(&app), "Show 1 done");
    click(&mut app, area.x + 5, fold);
    let grid = screen(&app);
    let row = row_of(&grid, "Ship the release");
    assert!(grid.row_text(row).contains('☑'), "{}", grid.row_text(row));
    click(&mut app, area.x + 2, row);
    let grid = screen(&app);
    let row = row_of(&grid, "Ship the release");
    assert!(grid.row_text(row).contains('☐'), "{}", grid.row_text(row));
    let items = todos::list(root);
    assert_eq!(
        todos::effective(todos::find(&items, "Ship the release").unwrap(), &items),
        State::Todo,
        "and the log agrees"
    );
    // A fresh Cellix lists it under TO DO.
    let mut later = App::new(root.to_path_buf(), (160, 30));
    later.run(Command::ShowTodos);
    let text = screen(&later).text();
    let section = text.find("TO DO").expect("the section");
    assert!(text[section..].contains("Ship the release"), "{text}");
}

/// A narrow sidebar cuts a to-do's words short; the pointer over the row shows the whole
/// title, its id and who owns it.
#[test]
fn the_pointer_over_a_to_do_shows_its_whole_title_and_owner() {
    use cellix_render::Paint;
    let dir = tempfile::tempdir().unwrap();
    let long = "Fix the refund path so an unpaid order isn't refunded twice by the retry";
    todos::add(dir.path(), long, "Claude Code", "claude:s1", None, "").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (110, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let grid = screen(&app);
    assert!(!grid.text().contains(long), "the row is cut short");
    let row = row_of(&grid, "Fix the refund");
    assert!(
        matches!(
            app.route
                .window(|w| w
                    .todo_view()?
                    .hit(area, area.x + 5, row, &*app.view.measure))
                .unwrap_or_else(|| app.todos.hit(area, area.x + 5, row, &*app.view.measure)),
            Some(crate::todos::Hit::Words { .. })
        ),
        "the row's words"
    );
    app.handle(mouse(cellix_input::MouseKind::Move, area.x + 5, row));
    assert_eq!(
        app.route.window(|w| w.hover).unwrap_or(app.view.hover),
        Some((area.x + 5, row)),
        "the pointer rests there"
    );
    let grid = screen(&app);
    let painted: Vec<&str> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let tip = painted.join("\n");
    // Its lines read as one run: the title wraps inside the sidebar, so a pair of words
    // may sit either side of a line's end.
    let flat = tip.split('\n').collect::<Vec<_>>().join(" ");
    let cells = grid.text();
    assert!(
        flat.contains("refunded twice") || cells.contains("refunded twice"),
        "its whole title: {tip:?} / {cells}"
    );
    assert!(
        flat.contains("Claude Code") || cells.contains("Claude Code"),
        "and its owner: {tip:?} / {cells}"
    );
    // The tip keeps inside the sidebar's panel: its box's right edge is at the panel's edge
    // or left of it, never out over the file beside it.
    use cellix_render::UNIT;
    let box_right = grid
        .paint
        .iter()
        .filter_map(|paint| match paint {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == app.view.theme.popup && bounds.x < i32::from(area.right()) * UNIT => {
                Some(bounds.x + bounds.w)
            }
            _ => None,
        })
        .max()
        .expect("the tip's box");
    assert!(
        box_right <= i32::from(area.right()) * UNIT,
        "{} px past the panel",
        (box_right - i32::from(area.right()) * UNIT) as f32 / UNIT as f32
    );
}

/// The dialog's marks read as controls: they are the page's toolbar now, inside the
/// description's box along its top, in the page's quiet colour for its tools, not a disabled
/// grey; under the box the priority's row stands with the buttons a row under it, so their
/// raise doesn't crowd it. (Until the toolbar came into the box, a row of letter chips stood
/// on the first row under it, in the tab's colour.)
#[test]
fn the_to_do_dialogs_marks_read_as_controls_and_keep_their_air() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    app.run(Command::ShowTodos);
    let add = row_of(&screen(&app), "+ Add a To-do");
    let area = app.todo_test_area();
    click(&mut app, area.x + 5, add);
    typed(&mut app, "Plan the release");
    let Some(form) = &app.test_todo_form() else {
        panic!("the dialog");
    };
    let dialog = app.todo_form_area(form);
    let description = app.todo_form_description(form);
    // The toolbar is the box's first row, inside it.
    let bar = app.todo_form_toolbar(form);
    assert_eq!(
        (bar.y, bar.x, bar.w),
        (description.y, description.x, description.w)
    );
    // Under the box the priority's label, its segments under that from the fields' left
    // edge, and the buttons the row under them.
    let buttons_row = app.todo_form_button_row(form);
    let priority_row = app.todo_form_priority_row();
    // Then the Owner's label and box, and the buttons the row under it.
    assert_eq!(
        (dialog.y + priority_row, dialog.y + buttons_row),
        (description.bottom() + 1, description.bottom() + 4),
        "the priority's row, then the Owner's, between the box and the buttons"
    );
    assert_eq!(app.todo_form_owner_row(), priority_row + 2);
    let segments = app.todo_form_priorities(form);
    assert_eq!(
        segments.first().map(|(rect, _)| rect.x),
        Some(description.x)
    );
    assert!(
        segments.windows(2).all(|pair| pair[0].0.w == pair[1].0.w),
        "segments alike: {segments:?}"
    );
    assert!(
        dialog.h > buttons_row,
        "and the dialog holds the buttons' row"
    );
    // The bar's B is painted in the page's toolbar's colour for a tool not in use, not the
    // gutter's grey, and inside the box's rows.
    let grid = screen(&app);
    let bold: Vec<_> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text { text, color, y, .. } if text == "B" => Some((*color, *y)),
            _ => None,
        })
        .collect();
    assert_ne!(app.view.theme.status.fg, app.view.theme.gutter.fg);
    assert!(
        bold.iter()
            .all(|(_, y)| *y >= cellix_render::units(f32::from(description.y) - 1.0)),
        "{bold:?}"
    );
    assert_eq!(
        bold.first().map(|(colour, _)| *colour),
        Some(app.view.theme.status.fg),
        "the marks are quiet controls, not disabled: {}",
        grid.text()
    );
}

/// The keyboard's way to a to-do: To-dos: Open a To-do… lists them by id and title, typing
/// filters them, and Enter opens the one in front's dialog.
#[test]
fn the_palette_opens_a_to_do_by_typing_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    todos::add(
        root,
        "Write the notes",
        "Claude Code",
        "claude:s1",
        None,
        "",
    )
    .unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    app.run(Command::OpenTodoList);
    assert!(
        app.route
            .window(|w| w.palette.is_open())
            .unwrap_or(matches!(app.view.overlay, Overlay::Palette(_))),
        "the list"
    );
    let text = screen(&app).text();
    assert!(
        text.contains("Write the notes") && text.contains("Claude Code"),
        "{text}"
    );
    typed(&mut app, "notes");
    key(&mut app, Key::Enter);
    match app.test_todo_form() {
        Some(form) => {
            assert_eq!(form.title.text(), "Write the notes");
            assert_eq!(form.owner, "Claude Code");
        }
        _ => panic!("its dialog: {}", screen(&app).text()),
    }
}

/// The dialog's buttons answer on all of what's painted, raised in its row and a little past
/// its top: a press at the paint's top edge and one at its foot both save.
#[test]
fn the_to_do_dialogs_save_answers_at_the_edges_of_its_paint() {
    use cellix_input::MouseKind;
    for edge in ["top", "foot"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        todos::add(root, "Existing", "you", "you", None, "").unwrap();
        let mut app = App::new(root.to_path_buf(), (160, 30));
        app.set_measure(Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
        app.run(Command::ShowTodos);
        let area = app.todo_test_area();
        let add = row_of(&screen(&app), "+ Add a To-do");
        click(&mut app, area.x + 5, add);
        typed(&mut app, "Plan the release");
        let (buttons, row, raise) = match &app.test_todo_form() {
            Some(form) => (
                app.todo_form_buttons(form),
                app.todo_form_area(form).y + app.todo_form_button_row(form),
                app.todo_form_lifts().1,
            ),
            _ => panic!("the dialog"),
        };
        // Cancel first, the primary Save at the pair's right.
        assert!(buttons[0].0.contains("Cancel"), "{buttons:?}");
        assert!(
            buttons[1].0.contains("Save") || buttons[1].0.contains("Add"),
            "{buttons:?}"
        );
        assert!(
            buttons[1].1 > buttons[0].1,
            "the primary at the right: {buttons:?}"
        );
        let (_, x) = &buttons[1];
        // The paint's edges, in the pointer's own place: top just inside 0.06, foot inside
        // 0.94, each raised as the paint is.
        let fine_y = match edge {
            "top" => row as f32 + 0.07 - raise,
            _ => row as f32 + 0.93 - raise,
        };
        let at = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                x: x + 1,
                // The raised paint can start in the preceding cell.
                y: fine_y.floor() as u16,
                fine_x: (x + 1) as f32,
                fine_y,
                mods: Mods::default(),
            })
        };
        app.handle(at(MouseKind::Left));
        app.handle(at(MouseKind::Up));
        assert!(
            matches!(app.view.overlay, Overlay::None) && app.test_todo_form().is_none(),
            "the {edge} edge saved: {}",
            screen(&app).text()
        );
        assert!(
            todos::list(root)
                .iter()
                .any(|item| item.text == "Plan the release")
        );
    }
}

/// Both fields changed elsewhere while the person changed both settle one after the other:
/// each confirmation is for the value it was told of, so the two don't take turns telling.
#[test]
fn both_fields_changed_meanwhile_settle_one_after_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Fix the sort");
    click(&mut app, area.x + 5, row);
    typed(&mut app, "New ");
    key(&mut app, Key::Tab);
    typed(&mut app, "Mine.");
    todos::edit(root, &id, "Sorted by the agent").unwrap();
    todos::describe(root, &id, "Theirs.").unwrap();
    // The title is told of first, and nothing is written yet.
    ctrl_enter(&mut app);
    let items = todos::list(root);
    let item = todos::find(&items, "Sorted by the agent").expect("the agent's");
    assert_eq!(item.description, "Theirs.", "nothing written yet");
    let text = screen(&app).text();
    assert!(text.contains("Its title changed meanwhile"), "{text}");
    // The second press confirms the title and tells of the description.
    ctrl_enter(&mut app);
    let text = screen(&app).text();
    assert!(
        text.contains("Its description changed meanwhile"),
        "the second field told of: {text}"
    );
    let items = todos::list(root);
    let item = todos::find(&items, "Sorted by the agent").expect("the agent's still");
    assert_eq!(item.description, "Theirs.", "still nothing written");
    // The third press confirms the description, and both of the person's are written.
    ctrl_enter(&mut app);
    let items = todos::list(root);
    let item = todos::find(&items, "New Fix the sort").expect("the person's title");
    assert_eq!(item.description, "Mine.");
    assert!(
        matches!(app.view.overlay, Overlay::None) && app.test_todo_form().is_none(),
        "the dialog closed"
    );
}

/// A confirmation is for the value the person was shown: changed again after it, the field
/// is told of again rather than overwritten unseen.
#[test]
fn a_change_made_again_after_a_confirmation_is_told_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Fix the sort");
    click(&mut app, area.x + 5, row);
    typed(&mut app, "New ");
    todos::edit(root, &id, "First rename").unwrap();
    ctrl_enter(&mut app); // told of First rename
    todos::edit(root, &id, "Second rename").unwrap();
    ctrl_enter(&mut app); // a new value: told of again
    let text = screen(&app).text();
    assert!(
        text.contains("Second rename"),
        "told of the new one: {text}"
    );
    let items = todos::list(root);
    assert!(
        todos::find(&items, "Second rename").is_some(),
        "nothing overwritten unseen"
    );
    ctrl_enter(&mut app); // confirmed for Second rename: the person's title stands
    let items = todos::list(root);
    assert!(
        todos::find(&items, "New Fix the sort").is_some(),
        "now written"
    );
}

/// A child whose parent was removed while its dialog was open is not written at the top:
/// the store refuses it, and the dialog keeps its words.
#[test]
fn a_child_of_a_removed_parent_is_not_written_at_the_top() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = todos::add(root, "Ship the release", "you", "you", None, "").unwrap();
    todos::add(root, "Write the notes", "you", "you", Some(&parent), "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    // The + on the parent's row opens the dialog for a child (cells: in the owner's place).
    let row = row_of(&screen(&app), "Ship the release");
    // Drawn under the pointer, as a person's is there before they press.
    point_at(&mut app, row);
    click(&mut app, area.right() - 4, row);
    assert!(
        screen(&app).text().contains("New To-do"),
        "the child's dialog"
    );
    typed(&mut app, "Check the docs");
    todos::remove(root, &parent).unwrap();
    ctrl_enter(&mut app);
    let text = screen(&app).text();
    assert!(
        app.test_todo_form()
            .is_some_and(|form| form.title.text() == "Check the docs"),
        "the dialog stays: {text}"
    );
    assert!(text.contains("Could not save"), "{text}");
    assert!(
        !todos::list(root)
            .iter()
            .any(|item| item.text == "Check the docs"),
        "nothing at the top"
    );
}

/// The view reads only the lines an agent appended since its last read; a log made shorter
/// was rewritten and is read whole. Either way it holds exactly what a whole read makes.
#[test]
fn a_reload_reads_only_what_was_appended_and_a_shorter_log_whole() {
    let (dir, mut app) = seeded();
    let root = dir.path();
    assert_eq!(app.todos.items, todos::list(root));

    // An agent appends: the view applies just those lines, and comes to the whole read.
    let late = todos::add(root, "Check the bounds", "Codex", "codex:s2", None, "").unwrap();
    todos::set(root, &late, State::Done).unwrap();
    assert!(app.poll());
    assert_eq!(app.todos.items, todos::list(root));

    // A line half written waits for its newline, then is read once.
    let path = root.join(".cellix").join("todos.jsonl");
    let log = fs::read_to_string(&path).unwrap();
    let line = format!(
        "{{\"kind\":\"edit\",\"at\":1,\"id\":\"{late}\",\"text\":\"Check both bounds\"}}\n"
    );
    let (first, rest) = line.split_at(line.len() / 2);
    fs::write(&path, format!("{log}{first}")).unwrap();
    assert!(app.poll());
    assert_eq!(app.todos.items, todos::list(root));
    fs::write(&path, format!("{log}{line}")).unwrap();
    assert!(app.poll());
    assert_eq!(app.todos.items, todos::list(root));
    assert!(
        app.todos
            .items
            .iter()
            .any(|item| item.text == "Check both bounds"),
        "{:?}",
        app.todos.items
    );
    assert!(!rest.is_empty());

    // A log shorter than what was read was rewritten, not appended to: it is read whole.
    fs::write(
        &path,
        "{\"kind\":\"add\",\"at\":1,\"id\":\"fresh\",\"text\":\"Only this one\",\
         \"owner\":\"you\",\"source\":\"you\"}\n",
    )
    .unwrap();
    assert!(app.poll());
    assert_eq!(app.todos.items, todos::list(root));
    assert_eq!(app.todos.items.len(), 1, "{:?}", app.todos.items);
}

/// The column on `y` where the cells spell `words`, read off the cells as `column_of` reads
/// a glyph.
fn words_column(grid: &Grid, y: u16, words: &str) -> Option<u16> {
    let first = words.chars().next()?.to_string();
    (0..grid.width()).find(|x| {
        grid.cell(*x, y).symbol == first && {
            let run: String = (*x..grid.width().min(x + words.chars().count() as u16))
                .map(|x| grid.cell(x, y).symbol.clone())
                .collect();
            run == words
        }
    })
}

/// Every to-do has its number, quiet before its title, the titles starting together on one
/// column; a log from before numbers is numbered in the order its items were made, a
/// removed one's number retired, and the numbers written back once. The dialog's header
/// says the number.
#[test]
fn a_to_dos_number_stands_before_its_title_and_an_old_log_is_numbered_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".cellix")).unwrap();
    // As 0.18 wrote it: no numbers at all.
    let old = [
        r#"{"kind":"add","at":1,"id":"a1","text":"Fix the sort","owner":"you","source":"you"}"#,
        r#"{"kind":"add","at":2,"id":"b2","text":"Read the code","owner":"you","source":"you","parent":"a1"}"#,
        r#"{"kind":"add","at":3,"id":"c3","text":"Gone again","owner":"you","source":"you"}"#,
        r#"{"kind":"remove","at":4,"id":"c3"}"#,
    ];
    let path = root.join(".cellix").join("todos.jsonl");
    fs::write(&path, old.join("\n") + "\n").unwrap();
    for n in 0..9 {
        todos::add(root, &format!("Later {n}"), "you", "you", None, "").unwrap();
    }
    let mut app = App::new(root.to_path_buf(), (160, 40));
    app.run(Command::ShowTodos);
    let grid = screen(&app);
    let area = app.todo_test_area();
    let fix = grid.row_text(row_of(&grid, "Fix the sort"));
    assert!(fix.contains("#1 ") && !fix.contains("#3"), "{fix:?}");
    let read = grid.row_text(row_of(&grid, "Read the code"));
    assert!(
        read.contains("#2 "),
        "a sub-task from the same sequence: {read:?}"
    );
    let later = grid.row_text(row_of(&grid, "Later 0"));
    assert!(
        later.contains("#4 "),
        "the removed third's number retired: {later:?}"
    );
    assert!(
        grid.row_text(row_of(&grid, "Later 8")).contains("#12 "),
        "{}",
        grid.text()
    );
    // One column for the numbers, as wide as the widest: every title starts on it.
    let title = |words: &str| words_column(&grid, row_of(&grid, words), words);
    assert_eq!(title("Fix the sort"), title("Later 8"), "#1 and #12 alike");
    // Written back once: the log holds one line of numbers, and a second Cellix reading it
    // writes none.
    let numbered = |path: &std::path::Path| {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|line| line.contains("\"kind\":\"number\""))
            .count()
    };
    assert_eq!(numbered(&path), 1);
    app.poll();
    let mut again = App::new(root.to_path_buf(), (160, 40));
    again.run(Command::ShowTodos);
    assert_eq!(numbered(&path), 1, "nothing written twice");
    assert_eq!(app.todos.items, todos::list(root));
    assert_eq!(again.todos.items, todos::list(root));
    // The dialog's header says the number, not the id's letters.
    let y = row_of(&grid, "Later 8");
    click(&mut app, area.x + 6, y);
    let text = screen(&app).text();
    assert!(text.contains("you · #12"), "{text}");

    // Where there are pictures, the number is painted quiet, smaller than the words, and the
    // titles still start together.
    key(&mut app, Key::Esc);
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let painted = |words: &str| {
        grid.paint.iter().find_map(|paint| match paint {
            Paint::Text {
                text,
                x,
                color,
                font,
                ..
            } if text == words => Some((*x, *color, font.size)),
            _ => None,
        })
    };
    let (one, colour, size) = painted("#1").expect("the number painted");
    assert_eq!(colour, app.view.theme.tab.fg, "quiet");
    assert!(size < 100, "smaller than the words: {size}");
    let (twelve, ..) = painted("#12").expect("#12 painted");
    assert_eq!(one, twelve, "the numbers start together");
    let (fix, ..) = painted("Fix the sort").expect("its title");
    let (last, ..) = painted("Later 8").expect("its title");
    assert_eq!(fix, last, "and so do the titles");
    assert!(fix > one, "the title after its number");
}

/// A to-do's priority has a mark of its own on its row, its shape and its colour both saying
/// it, and the list goes by it within each state, highest first; the dialog picks it on a row
/// of its own, by the pointer and by the keyboard, and a new to-do is made with one.
#[test]
fn a_to_dos_priority_is_marked_sorted_first_and_picked_in_its_dialog() {
    use todos::Priority;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let add = |text: &str, priority| {
        todos::add_new(
            root,
            todos::New {
                text,
                owner: "you",
                source: "you",
                priority,
                ..todos::New::default()
            },
        )
        .unwrap()
    };
    add("Plain one", Priority::None);
    add("Low one", Priority::Low);
    add("Urgent one", Priority::Urgent);
    add("Medium one", Priority::Medium);
    add("High one", Priority::High);
    let mut app = App::new(root.to_path_buf(), (160, 40));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let grid = screen(&app);
    let order = [
        "Urgent one",
        "High one",
        "Medium one",
        "Low one",
        "Plain one",
    ];
    let rows: Vec<u16> = order.iter().map(|words| row_of(&grid, words)).collect();
    assert!(
        rows.windows(2).all(|pair| pair[0] < pair[1]),
        "highest first: {rows:?}\n{}",
        grid.text()
    );
    // On cells each has its glyph in its colour: urgent's `!` and high's bars clearly, in
    // the error's and the warning's colours, medium's and low's quietly.
    let marks = [
        ("Urgent one", "!", app.view.theme.error),
        ("High one", "▆", app.view.theme.warning()),
        ("Medium one", "▄", app.view.theme.tab.fg),
        ("Low one", "▂", app.view.theme.tab.fg),
    ];
    for (words, glyph, colour) in marks {
        let y = row_of(&grid, words);
        let x = column_of(&grid, area, y, glyph)
            .unwrap_or_else(|| panic!("{words:?}'s mark {glyph:?}: {}", grid.row_text(y)));
        assert_eq!(grid.cell(x, y).style.fg, colour, "{words:?}'s colour");
        assert!(
            x < words_column(&grid, y, words).unwrap(),
            "before the title"
        );
    }
    let plain = grid.row_text(row_of(&grid, "Plain one"));
    assert!(
        !["!", "▆", "▄", "▂"]
            .iter()
            .any(|glyph| plain.contains(glyph)),
        "none has no mark: {plain:?}"
    );
    // Marked or not, the titles start together.
    let title = |words: &str| words_column(&grid, row_of(&grid, words), words);
    assert_eq!(title("Plain one"), title("Urgent one"));
    assert_eq!(title("Low one"), title("High one"));

    // Where there are pictures, the marks are drawn: urgent a filled square in the error's
    // red, high three bars lit in the warning's amber, medium two of three and low one.
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let fills = |colour: cellix_render::Rgb| {
        grid.paint
            .iter()
            .filter(
                |paint| matches!(paint, Paint::Panel { fill: Some(fill), .. } if *fill == colour),
            )
            .count()
    };
    let panels: Vec<Option<cellix_render::Rgb>> = grid
        .paint
        .iter()
        .filter_map(|paint| match paint {
            Paint::Panel { fill, .. } => Some(*fill),
            _ => None,
        })
        .collect();
    let square = panels
        .iter()
        .position(|fill| *fill == Some(app.view.theme.error))
        .expect("urgent's square");
    // Its `!` is cut out of it in the row's own ground, a stroke and a dot.
    let ground = panels[square + 1].expect("the `!`");
    assert_eq!(panels[square + 2], Some(ground));
    assert_ne!(ground, app.view.theme.error);
    assert_eq!(fills(app.view.theme.warning()), 3, "high's three bars lit");
    assert_eq!(
        fills(app.view.theme.tab.fg),
        3,
        "medium's two lit and low's one"
    );
    let faint = crate::theme::mix(ground, app.view.theme.tab.fg, 0.32);
    assert_eq!(fills(faint), 3, "medium's one unlit bar and low's two");
    app.set_measure(Rc::new(cellix_render::CellMeasure));

    // The dialog's row picks it: Plain one made High by the pointer, and saved.
    let grid = screen(&app);
    click(&mut app, area.x + 8, row_of(&grid, "Plain one"));
    let segments = match &app.test_todo_form() {
        Some(form) => {
            assert_eq!(form.priority, Priority::None);
            app.todo_form_priorities(form)
        }
        _ => panic!("the dialog: {}", screen(&app).text()),
    };
    let text = screen(&app).text();
    for word in ["Priority", "None", "Low", "Medium", "High", "Urgent"] {
        assert!(text.contains(word), "{word:?} in the dialog:\n{text}");
    }
    let (high, _) = *segments
        .iter()
        .find(|(_, priority)| *priority == Priority::High)
        .expect("a segment for high");
    // The picked one is filled as a pick is, on the cell tier too.
    let none = segments[0].0;
    assert_eq!(
        screen(&app).cell(none.x, none.y).style.bg,
        app.view.theme.pick
    );
    click(&mut app, high.x + 1, high.y);
    assert_eq!(
        screen(&app).cell(high.x, high.y).style.bg,
        app.view.theme.pick
    );
    // On a taller row the ring must clear the descender in "High".
    let chip = screen(&app)
        .paint
        .iter()
        .find_map(|paint| match paint {
            Paint::Panel {
                bounds,
                border: Some(_),
                ..
            } if bounds.x == cellix_render::units(f32::from(high.x) + 0.1)
                && bounds.y / cellix_render::UNIT == i32::from(high.y) =>
            {
                Some(*bounds)
            }
            _ => None,
        })
        .expect("the selected priority has a ring");
    let (_, height) = cellix_render::stood(chip.y, chip.h, 50.0, 37.0);
    assert!(height >= 37.0, "a 37 px line inside a {height} px ring");
    ctrl_enter(&mut app);
    let items = todos::list(root);
    assert_eq!(
        todos::find(&items, "Plain one").map(|item| item.priority),
        Some(Priority::High)
    );
    let grid = screen(&app);
    assert!(
        row_of(&grid, "Plain one") < row_of(&grid, "Medium one"),
        "it moved up with its priority:\n{}",
        grid.text()
    );

    // By the keyboard: Tab to the row past the description and its toolbar, and the arrows
    // step along it.
    click(&mut app, area.x + 8, row_of(&grid, "Low one"));
    key(&mut app, Key::Tab);
    key(&mut app, Key::Tab);
    key(&mut app, Key::Tab);
    key(&mut app, Key::Right);
    ctrl_enter(&mut app);
    let items = todos::list(root);
    assert_eq!(
        todos::find(&items, "Low one").map(|item| item.priority),
        Some(Priority::Medium)
    );
    // A new one is made with the priority picked: End takes the row's last, urgent.
    let grid = screen(&app);
    click(&mut app, area.x + 5, row_of(&grid, "+ Add a To-do"));
    typed(&mut app, "Fix the leak");
    key(&mut app, Key::Tab);
    key(&mut app, Key::Tab);
    key(&mut app, Key::Tab);
    key(&mut app, Key::End);
    ctrl_enter(&mut app);
    let items = todos::list(root);
    let leak = todos::find(&items, "Fix the leak").expect("it was made");
    assert_eq!(leak.priority, Priority::Urgent);
    let grid = screen(&app);
    assert!(row_of(&grid, "Fix the leak") < row_of(&grid, "High one"));
}

/// Presses Ctrl and a letter.
fn ctrl(app: &mut App, letter: char) {
    app.handle(Event::Key(KeyEvent {
        key: Key::Char(letter),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
}

/// The description holds what's being written: the dialog's, or the one a tool's menu or
/// picker stands over.
fn description(app: &App) -> String {
    match (&app.test_todo_form(), &app.view.todo_under) {
        (Some(form), _) | (_, Some(form)) => form.description.text().to_string(),
        _ => panic!("no dialog: {}", screen(app).text()),
    }
}

/// Presses the toolbar's button for `tool` in the open dialog.
fn press_tool(app: &mut App, tool: crate::toolbar::Tool) {
    let Some(form) = &app.test_todo_form() else {
        panic!("the dialog");
    };
    let row = app.todo_form_toolbar(form);
    let button = crate::toolbar::layout(row, crate::toolbar::Bar::Description)
        .into_iter()
        .find(|button| button.tool == tool)
        .unwrap_or_else(|| panic!("{tool:?} on the bar"));
    let y = f32::from(row.y) + 0.5 - app.todo_form_lifts().0;
    for kind in [cellix_input::MouseKind::Left, cellix_input::MouseKind::Up] {
        let Event::Mouse(mut press) = mouse(kind, button.x + 1, y as u16) else {
            unreachable!()
        };
        press.fine_y = y;
        app.handle(Event::Mouse(press));
    }
}

/// Presses the words `words` on the screen, where a menu shows them.
fn press_words(app: &mut App, words: &str) {
    let grid = screen(app);
    let y = row_of(&grid, words);
    let x = words_column(&grid, y, words).expect("the words' column");
    click(app, x + 1, y);
}

/// The description's box has the Markdown page's own toolbar along its top, inside its
/// border, with the page's tools less the review's; each writes the description's Markdown as
/// the page's writes a page's source, with undo, through the same menus and pickers, and the
/// dialog comes back after them. Narrow, what doesn't fit is in the bar's own More. The row of
/// letter chips that stood under the box is gone.
#[test]
fn the_description_box_has_the_pages_toolbar_along_its_top() {
    use crate::toolbar::Tool;
    use cellix_input::Format;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 40));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let add = row_of(&screen(&app), "+ Add a To-do");
    click(&mut app, area.x + 5, add);
    typed(&mut app, "Plan the release");
    key(&mut app, Key::Tab);

    // The bar stands inside the box, on its first row, every button within its sides.
    let Some(form) = &app.test_todo_form() else {
        panic!("the dialog");
    };
    let frame = app.todo_form_description(form);
    let row = app.todo_form_toolbar(form);
    assert_eq!((row.y, row.x, row.w), (frame.y, frame.x, frame.w));
    let placed = crate::toolbar::layout(row, crate::toolbar::Bar::Description);
    assert!(
        placed
            .iter()
            .all(|b| b.x > frame.x && b.x + b.width < frame.right())
    );
    let tools: Vec<Tool> = placed.iter().map(|b| b.tool).collect();
    for tool in [
        Tool::Styles,
        Tool::Format(Format::Bold),
        Tool::Format(Format::Italic),
        Tool::Format(Format::Strikethrough),
        Tool::Format(Format::Code),
        Tool::Format(Format::Link),
        Tool::Format(Format::Bullet),
        Tool::Format(Format::Numbered),
        Tool::Format(Format::Task),
        Tool::Format(Format::Quote),
        Tool::Math,
        Tool::Table,
        Tool::Image,
        Tool::Diagram,
        Tool::Format(Format::Rule),
    ] {
        assert!(tools.contains(&tool), "{tool:?}: {tools:?}");
    }
    assert!(!tools.contains(&Tool::Comment) && !tools.contains(&Tool::Track));
    // Under the box is the priority's row now, not a row of chips.
    let grid = screen(&app);
    let under = grid.row_text(frame.bottom());
    assert!(under.contains("Priority"), "{under:?}");
    assert!(
        grid.row_text(row.y).contains("Text"),
        "the paragraph's style on the bar: {}",
        grid.row_text(row.y)
    );

    // Bold wraps the selection, and undo takes it back.
    typed(&mut app, "fix the cache");
    ctrl(&mut app, 'a');
    press_tool(&mut app, Tool::Format(Format::Bold));
    assert_eq!(description(&app), "**fix the cache**");
    ctrl(&mut app, 'z');
    assert_eq!(description(&app), "fix the cache");
    // Ctrl+I, as on a page.
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'i');
    assert_eq!(description(&app), "*fix the cache*");
    ctrl(&mut app, 'z');

    // A link asks for its address, over the dialog, which comes back with the link in.
    ctrl(&mut app, 'a');
    press_tool(&mut app, Tool::Format(Format::Link));
    let grid = screen(&app);
    assert!(
        grid.text().contains("Link address"),
        "asks for the link address"
    );
    if app.route.window(|_| ()).is_none() {
        assert!(matches!(app.view.overlay, Overlay::Prompt(_)));
    }
    assert!(
        screen(&app).text().contains("New To-do"),
        "the dialog under it"
    );
    typed(&mut app, "https://example.test");
    key(&mut app, Key::Enter);
    assert!(app.test_todo_form().is_some(), "back");
    assert_eq!(description(&app), "[fix the cache](https://example.test)");

    // The heading menu makes the line a heading.
    ctrl(&mut app, 'a');
    key(&mut app, Key::Backspace);
    typed(&mut app, "Notes");
    press_tool(&mut app, Tool::Styles);
    assert!(
        app.route
            .window(|w| w.menu.is_some())
            .unwrap_or(matches!(app.view.overlay, Overlay::Menu(_))),
        "the heading menu"
    );
    let menu = screen(&app);
    assert!(
        menu.cursor.is_none() && menu.caret.is_none(),
        "the description caret is hidden under its menu"
    );
    press_words(&mut app, "Heading 2");
    assert!(app.test_todo_form().is_some());
    assert_eq!(description(&app), "## Notes");
    let grid = screen(&app);
    assert!(grid.row_text(row.y).contains("Heading 2"));

    // A table, from the page's picker, below the line, its first heading to type over.
    press_tool(&mut app, Tool::Table);
    assert!(screen(&app).text().contains("3 rows, 3 columns"));
    if app.route.window(|_| ()).is_none() {
        assert!(matches!(app.view.overlay, Overlay::TablePicker(_)));
    }
    key(&mut app, Key::Enter);
    assert!(app.test_todo_form().is_some());
    assert!(
        description(&app).starts_with("## Notes\n\n| Column 1"),
        "{:?}",
        description(&app)
    );
    typed(&mut app, "Step");
    assert!(
        description(&app).contains("| Step"),
        "{:?}",
        description(&app)
    );
    // A diagram, from its menu of templates, fenced.
    press_tool(&mut app, Tool::Diagram);
    assert!(
        app.route
            .window(|w| w.menu.is_some())
            .unwrap_or(matches!(app.view.overlay, Overlay::Menu(_)))
    );
    assert!(screen(&app).text().contains("Flowchart"));
    key(&mut app, Key::Down);
    key(&mut app, Key::Enter);
    assert!(
        description(&app).contains("```mermaid"),
        "{:?}",
        description(&app)
    );
    // Escape from a menu leaves the description as it was, and the dialog open.
    let before = description(&app);
    press_tool(&mut app, Tool::Image);
    key(&mut app, Key::Esc);
    assert!(app.test_todo_form().is_some());
    assert_eq!(description(&app), before);

    // By the keyboard: Tab from the box to its bar, End to its last tool, the divider, and
    // Enter presses it, under the box's last line.
    app.handle(Event::Key(KeyEvent {
        key: Key::End,
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
    key(&mut app, Key::Tab);
    key(&mut app, Key::End);
    key(&mut app, Key::Enter);
    assert!(
        description(&app).ends_with("---"),
        "{:?}",
        description(&app)
    );
    ctrl_enter(&mut app);
    let items = todos::list(root);
    let saved = todos::find(&items, "Plan the release").expect("saved");
    assert!(saved.description.starts_with("## Notes"), "{saved:?}");
    assert!(saved.description.contains("| Step"));
    assert!(saved.description.ends_with("---"));

    // Narrow, the tools that don't fit are in the bar's More, which uses them the same way.
    let mut app = App::new(root.to_path_buf(), (60, 34));
    app.run(Command::ShowTodos);
    app.run(Command::OpenTodoList);
    typed(&mut app, "Fix the sort");
    key(&mut app, Key::Enter);
    key(&mut app, Key::Tab);
    typed(&mut app, "A line");
    let Some(form) = &app.test_todo_form() else {
        panic!("the dialog");
    };
    let row = app.todo_form_toolbar(form);
    let hidden = crate::toolbar::overflow(row, crate::toolbar::Bar::Description);
    assert!(
        hidden.iter().any(|(name, _)| *name == "Divider"),
        "{hidden:?}"
    );
    press_tool(&mut app, Tool::More);
    press_words(&mut app, "Divider");
    assert_eq!(description(&app), "A line\n\n---");
}

/// A long description opens at its start, not scrolled to its end, and the wheel over its box
/// scrolls its rows, a row a notch, within its ends, with a thumb saying where it stands; the
/// caret stays where it was, and a key that moves it brings its row back into view.
#[test]
fn a_long_description_opens_at_its_start_and_scrolls_under_the_wheel() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Go live", "you", "you", None, "").unwrap();
    let lines: Vec<String> = (1..=12)
        .map(|n| format!("Paragraph {n:02} of it"))
        .collect();
    todos::describe(root, &id, &lines.join("\n")).unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 40));
    app.run(Command::ShowTodos);
    open_row(&mut app, "Go live");
    let frame = |app: &App| {
        let Some(form) = &app.test_todo_form() else {
            panic!("the dialog: {}", screen(app).text());
        };
        app.todo_form_description(form)
    };
    let box_rect = frame(&app);
    // The rows of words shown in the box, under its toolbar.
    let shown = |app: &App| -> Vec<String> {
        let grid = screen(app);
        (box_rect.y + 1..box_rect.bottom())
            .map(|y| {
                (box_rect.x + 1..box_rect.right().saturating_sub(1))
                    .map(|x| grid.cell(x, y).symbol.clone())
                    .collect::<String>()
                    .trim()
                    .to_string()
            })
            .collect()
    };
    let caret = |app: &App| match &app.test_todo_form() {
        Some(form) => form.description.caret(),
        _ => panic!("the dialog"),
    };
    let thumb_rows = |app: &App| -> Vec<u16> {
        let grid = screen(app);
        let x = box_rect.right() - 1;
        (box_rect.y + 1..box_rect.bottom())
            .filter(|y| grid.cell(x, *y).symbol == "▐")
            .collect()
    };

    let first = shown(&app);
    assert_eq!(first[0], "Paragraph 01 of it", "from its start: {first:?}");
    assert!(
        !first.iter().any(|row| row.contains("Paragraph 12")),
        "{first:?}"
    );
    assert_eq!(caret(&app), 0, "the caret at its start too");
    let at_top = thumb_rows(&app);
    assert!(!at_top.is_empty(), "a thumb says there's more");
    assert_eq!(at_top[0], box_rect.y + 1, "at the top: {at_top:?}");

    // The wheel over the box scrolls it, a row a notch, and leaves the caret.
    let over = (box_rect.x + 10, box_rect.y + 3);
    for _ in 0..3 {
        app.handle(mouse(cellix_input::MouseKind::ScrollDown, over.0, over.1));
    }
    let scrolled = shown(&app);
    assert_eq!(scrolled[0], "Paragraph 04 of it", "{scrolled:?}");
    assert_eq!(caret(&app), 0, "the wheel moves no caret");
    assert!(thumb_rows(&app)[0] > at_top[0], "the thumb went down");
    // It stops at the end, the last row in the box's last row, and at the start.
    for _ in 0..20 {
        app.handle(mouse(cellix_input::MouseKind::ScrollDown, over.0, over.1));
    }
    let end = shown(&app);
    assert_eq!(end.last().unwrap(), "Paragraph 12 of it", "{end:?}");
    for _ in 0..20 {
        app.handle(mouse(cellix_input::MouseKind::ScrollUp, over.0, over.1));
    }
    assert_eq!(shown(&app)[0], "Paragraph 01 of it");

    // Scrolled away from the caret, a press on a row in view puts the caret there and the
    // rows stay put under the pointer.
    for _ in 0..5 {
        app.handle(mouse(cellix_input::MouseKind::ScrollDown, over.0, over.1));
    }
    let before = shown(&app);
    click(&mut app, box_rect.x + 3, box_rect.y + 2);
    assert_eq!(shown(&app), before, "the rows didn't move under the press");
    let Some(form) = &app.test_todo_form() else {
        panic!("the dialog");
    };
    // On the line pressed, the second in view.
    let text = form.description.text();
    let caret = form.description.caret();
    let line_start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let line = text[line_start..].lines().next().unwrap_or_default();
    assert_eq!(line, "Paragraph 07 of it", "the caret at {caret}");

    // The wheel takes it away again, and a key that moves the caret brings its row back.
    for _ in 0..20 {
        app.handle(mouse(cellix_input::MouseKind::ScrollDown, over.0, over.1));
    }
    assert!(
        !shown(&app)
            .iter()
            .any(|row| row.starts_with("Paragraph 07"))
    );
    key(&mut app, Key::Up);
    let back = shown(&app);
    assert_eq!(
        back[0], "Paragraph 06 of it",
        "the least scroll that shows it: {back:?}"
    );
    drop(dir);
}

/// The wheel moves a to-do's description as far as it moves a Markdown page, event for event:
/// a row an event in a trackpad's flood, and more as a wheel keeps turning, up to what the box
/// shows less a row. It moved a row a
/// notch whatever the pace, so a long description crawled where a page beside it ran (the
/// user, on 0.25.1: "tasks popup description scrolls could be smoother").
#[test]
fn a_descriptions_wheel_steps_as_a_pages_does() {
    use cellix_input::MouseKind::{ScrollDown, ScrollUp};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let page: String = (1..=400)
        .map(|n| format!("Paragraph {n} of the page.\n\n"))
        .collect();
    fs::write(root.join("notes.md"), page).unwrap();
    let id = todos::add(root, "Go live", "you", "you", None, "").unwrap();
    let steps: Vec<String> = (1..=200).map(|n| format!("Step {n:03}")).collect();
    todos::describe(root, &id, &steps.join("\n")).unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 40));
    app.clock = crate::clock::Clock::stopped();
    app.open(&root.join("notes.md")).unwrap();
    assert!(app.editors[0].rendered, "a rendered page");
    app.run(Command::ShowTodos);
    // Laid out, as a person has it before the wheel turns.
    screen(&app);

    // How far each event moved the page, at a gap between events, and then the description.
    let gap = |app: &App, ms: u64| app.clock.advance(std::time::Duration::from_millis(ms));
    let page_steps = |app: &mut App, kind, ms: u64, events: usize| -> Vec<usize> {
        gap(app, 1_000);
        (0..events)
            .map(|_| {
                let top = |app: &App| {
                    app.route
                        .window(|w| w.page_top().expect("the page"))
                        .unwrap_or_else(|| app.editors[0].top())
                };
                let before = top(app);
                gap(app, ms);
                app.handle(mouse(kind, 110, 20));
                top(app).abs_diff(before)
            })
            .collect()
    };
    // Read off the grid: the step the box's first row shows.
    let first_step = |app: &App| -> usize {
        let Some(form) = &app.test_todo_form() else {
            panic!("the dialog: {}", screen(app).text());
        };
        let text = app.todo_form_text(form);
        let grid = screen(app);
        let row: String = (text.x + 1..text.right().saturating_sub(1))
            .map(|x| grid.cell(x, text.y).symbol.clone())
            .collect();
        let number = row.trim().strip_prefix("Step ").unwrap_or_else(|| {
            panic!("a step in the box's first row: {row:?}");
        });
        number.parse().unwrap()
    };
    let box_steps = |app: &mut App, kind, ms: u64, events: usize| -> Vec<usize> {
        gap(app, 1_000);
        let over = {
            let Some(form) = &app.test_todo_form() else {
                panic!("the dialog");
            };
            let text = app.todo_form_text(form);
            (text.x + 10, text.y + 2)
        };
        (0..events)
            .map(|_| {
                let before = first_step(app);
                gap(app, ms);
                app.handle(mouse(kind, over.0, over.1));
                first_step(app).abs_diff(before)
            })
            .collect()
    };

    // A wheel turned on, a notch every 30 ms, gathers speed on the page; a trackpad's flood,
    // 2 ms apart, is a row an event; a slow wheel stays a row a notch.
    let paces = [(30, 24), (2, 20), (300, 4)];
    let on_page: Vec<_> = paces
        .iter()
        .map(|&(ms, events)| page_steps(&mut app, ScrollDown, ms, events))
        .collect();
    let back: Vec<_> = paces
        .iter()
        .map(|&(ms, events)| page_steps(&mut app, ScrollUp, ms, events))
        .collect();
    assert!(
        on_page[0].iter().any(|rows| *rows > 1),
        "a page gathers speed: {on_page:?}"
    );
    assert!(on_page[1].iter().all(|rows| *rows == 1), "{on_page:?}");
    assert!(on_page[2].iter().all(|rows| *rows == 1), "{on_page:?}");

    // The box moves as the page did, but never by more than it shows less a row, so a row of
    // what was in view stays: a page's fastest step is more than its five rows.
    let most = super::todos_form::DESCRIPTION_STEP;
    assert!(
        on_page[0].iter().any(|rows| *rows > most),
        "the page outruns the box at full speed: {on_page:?}"
    );
    let as_box = |steps: &[Vec<usize>]| -> Vec<Vec<usize>> {
        steps
            .iter()
            .map(|pace| pace.iter().map(|rows| (*rows).min(most)).collect())
            .collect()
    };
    open_row(&mut app, "Go live");
    assert_eq!(first_step(&app), 1, "it opens at its start");
    let in_box: Vec<_> = paces
        .iter()
        .map(|&(ms, events)| box_steps(&mut app, ScrollDown, ms, events))
        .collect();
    assert_eq!(in_box, as_box(&on_page), "down, as a page moves");
    let box_back: Vec<_> = paces
        .iter()
        .map(|&(ms, events)| box_steps(&mut app, ScrollUp, ms, events))
        .collect();
    assert_eq!(box_back, as_box(&back), "and back up");
    assert_eq!(first_step(&app), 1, "back at its start");
    drop(dir);
}

/// The pointer over the file beside the list is on none of its rows: a row's × is its last
/// column, and any point right of the list counted as that, so moving up and down over the
/// editor lit the rows level with it and opened their tips (the user: "even if I move mouse
/// outside of the tasks pane I see mouse hover running on tasks").
#[test]
fn the_pointer_beside_the_list_is_on_none_of_its_rows() {
    let (_dir, mut app) = seeded();
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Swap the lists");
    let tip = |app: &App| {
        let grid = screen(app);
        let painted: String = (grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        painted.contains("#3 · you") || grid.text().contains("#3 · you")
    };
    // Over the row's words, its tip shows.
    app.handle(mouse(cellix_input::MouseKind::Move, area.x + 6, row));
    assert!(tip(&app), "over the row, its tip");
    // Level with it over the file beside the list, and anywhere up and down there, nothing
    // of the list is hovered and no tip shows.
    for x in [area.right() + 1, area.right() + 30, app.size().0 - 2] {
        for y in area.y..area.bottom() {
            assert!(
                app.todos.hit(area, x, y, &*app.view.measure).is_none(),
                "({x}, {y}) beside the list hit it"
            );
        }
        app.handle(mouse(cellix_input::MouseKind::Move, x, row));
        assert!(
            !tip(&app),
            "a tip with the pointer at column {x}, beside the list"
        );
    }
    // Its own × is still its own.
    let right = area.right() - 2;
    assert!(
        matches!(
            app.todos.hit(area, right, row, &*app.view.measure),
            Some(crate::todos::Hit::Remove { .. })
        ),
        "the row's ×"
    );
}

/// A to-do's dialog says when it was made, beside its owner and number, for reading only:
/// typing in the dialog and saving leave it as it was. A new one's dialog says nothing of it.
/// From the user: "for tasks, I need read only creation date of the task in the popup".
#[test]
fn a_to_do_dialog_says_when_it_was_made() {
    let dir = tempfile::tempdir().unwrap();
    todos::add(dir.path(), "Write the notes", "you", "you", None, "").unwrap();
    let made = todos::list(dir.path())[0].at;
    assert!(made > 0, "the log says when it was made");
    let created = format!("created {}", crate::agent_task::date_time(made));
    let mut app = App::new(dir.path().to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let row = row_of(&screen(&app), "Write the notes");
    click(&mut app, area.x + 5, row);
    let text = screen(&app).text();
    assert!(text.contains(&format!("you · #1 · {created}")), "{text}");
    // Renamed and saved, it was still made when it was.
    key(&mut app, Key::End);
    for c in " today".chars() {
        key(&mut app, Key::Char(c));
    }
    ctrl_enter(&mut app);
    assert!(
        matches!(app.view.overlay, Overlay::None) && app.test_todo_form().is_none(),
        "saved"
    );
    let items = todos::list(dir.path());
    assert_eq!(items[0].text, "Write the notes today");
    assert_eq!(items[0].at, made);
    let row = row_of(&screen(&app), "Write the notes");
    click(&mut app, area.x + 5, row);
    assert!(
        screen(&app).text().contains(&created),
        "{}",
        screen(&app).text()
    );
    // A new one hasn't been made yet.
    key(&mut app, Key::Esc);
    let add = row_of(&screen(&app), "Add a To-do");
    click(&mut app, area.x + 5, add);
    let text = screen(&app).text();
    assert!(text.contains("New To-do"), "{text}");
    assert!(!text.contains("created"), "{text}");
}

/// A narrow dialog still offers every priority, its segments narrower and all alike: at their
/// full width, Urgent had no room at 58 columns.
#[test]
fn a_narrow_to_do_dialog_offers_every_priority() {
    let dir = tempfile::tempdir().unwrap();
    todos::add(dir.path(), "Write the notes", "you", "you", None, "").unwrap();
    for width in [58, 160] {
        let mut app = App::new(dir.path().to_path_buf(), (width, 34));
        app.run(Command::ShowTodos);
        open_first_task(&mut app);
        let Some(form) = &app.test_todo_form() else {
            panic!("the dialog");
        };
        let segments = app.todo_form_priorities(form);
        assert_eq!(segments.len(), 5, "{width}: {segments:?}");
        let widths: Vec<u16> = segments.iter().map(|(r, _)| r.w).collect();
        assert!(
            widths.iter().all(|w| *w == widths[0]),
            "{width}: {widths:?}"
        );
        let text = screen(&app).text();
        assert!(text.contains("Urgent"), "{width}: {text}");
    }
}

fn open_first_task(app: &mut App) {
    app.run(Command::OpenTodoList);
    key(app, Key::Enter);
    assert!(
        app.test_todo_form()
            .is_some_and(|form| form.title.text() == "Write the notes"),
        "{}",
        screen(app).text()
    );
}

/// A moment in full reads as day, month, year and time, a minute's accuracy.
#[test]
fn a_moment_reads_in_full() {
    let said = crate::agent_task::date_time(1_764_590_700_000);
    let words: Vec<&str> = said.split_whitespace().collect();
    assert_eq!(words.len(), 4, "{said}");
    assert!(words[2].ends_with(','), "{said}");
    assert!(said.contains("2025"), "{said}");
    assert_eq!(said.rsplit(' ').next().unwrap().len(), 5, "hh:mm: {said}");
}

/// The foot's buttons of the open dialog, and the row they stand on.
fn foot(app: &App) -> (Vec<super::todos_form::FootButton>, u16) {
    let shown = app
        .test_todo_form()
        .unwrap_or_else(|| panic!("the dialog: {}", screen(app).text()));
    let form = &shown;
    let row = app.todo_form_area(form).y + app.todo_form_button_row(form);
    (app.todo_form_foot(form), row)
}

/// Presses the foot's button that does `which`.
fn press_foot(app: &mut App, which: super::todos_form::Foot) {
    let (buttons, row) = foot(app);
    let button = buttons
        .iter()
        .find(|button| button.foot == which)
        .unwrap_or_else(|| panic!("{which:?} at the foot: {buttons:?}"));
    let grid = screen(app);
    let shown = grid.row_text(row);
    assert!(shown.contains(button.cells.trim()), "{which:?}: {shown}");
    click(app, button.x + 1, row);
}

/// Opens the dialog of the row that says `words`.
fn open_row(app: &mut App, words: &str) {
    let area = app.todo_test_area();
    let row = row_of(&screen(app), words);
    click(app, area.x + 5, row);
    assert!(
        app.test_todo_form().is_some(),
        "{words}'s dialog: {}",
        screen(app).text()
    );
}

/// Numbers and texts of what the log holds, in its order.
fn kept(root: &std::path::Path) -> Vec<(u64, String)> {
    todos::list(root)
        .into_iter()
        .map(|item| (item.number, item.text))
        .collect()
}

/// A to-do that exists has a quiet Delete at the foot's left, a new one hasn't. Pressing it
/// asks, in the foot, naming the to-do by its number; Keep it puts the foot back with nothing
/// removed, and Delete removes it as the list's Remove does, closes the dialog and says so.
#[test]
fn the_to_do_dialogs_delete_asks_first_and_removes_as_remove_does() {
    use super::todos_form::Foot;
    let seed = |root: &std::path::Path| {
        todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
        todos::add(root, "Write the notes", "you", "you", None, "").unwrap();
        todos::add(root, "Run the tour", "Codex", "codex:s2", None, "").unwrap();
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    seed(root);
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);

    // A new one has only Cancel and Add.
    let area = app.todo_test_area();
    let add = row_of(&screen(&app), "+ Add a To-do");
    click(&mut app, area.x + 5, add);
    let (buttons, row) = foot(&app);
    let feet: Vec<Foot> = buttons.iter().map(|button| button.foot).collect();
    assert_eq!(
        feet,
        [Foot::Cancel, Foot::Save, Foot::Give, Foot::GiveMenu],
        "no Delete on a new one"
    );
    assert!(!screen(&app).row_text(row).contains("Delete"));
    key(&mut app, Key::Esc);

    // One that exists: Delete at the fields' left edge, Cancel and Save at the right, in
    // that order, on the same row.
    open_row(&mut app, "Write the notes");
    let (buttons, row) = foot(&app);
    let feet: Vec<Foot> = buttons.iter().map(|button| button.foot).collect();
    assert_eq!(
        feet,
        [
            Foot::Delete,
            Foot::Cancel,
            Foot::Save,
            Foot::Give,
            Foot::GiveMenu
        ]
    );
    let Some(form) = &app.test_todo_form() else {
        unreachable!()
    };
    assert_eq!(
        buttons[0].x,
        app.todo_form_area(form).x + 2,
        "at the fields' edge"
    );
    let text = screen(&app).row_text(row);
    let (d, c, s) = (
        text.find("Delete").expect("Delete drawn"),
        text.find("Cancel").expect("Cancel drawn"),
        text.find("Save").expect("Save drawn"),
    );
    assert!(d < c && c < s, "{text}");
    // Its words are in the error's red, as a quiet button: no chip, the dialog's ground.
    let x = buttons[0].x;
    let cell = screen(&app).cell(x, row).clone();
    assert_eq!(cell.style.fg, app.view.theme.error, "red words");
    assert_eq!(cell.style.bg, app.view.theme.popup, "no fill");

    // Pressed, the foot asks, by its number, and nothing is removed yet.
    press_foot(&mut app, Foot::Delete);
    let (buttons, row) = foot(&app);
    let feet: Vec<Foot> = buttons.iter().map(|button| button.foot).collect();
    assert_eq!(feet, [Foot::Remove, Foot::Keep], "Delete, then Keep it");
    let text = screen(&app).row_text(row);
    assert!(
        text.contains("Delete #2 for you and every agent?"),
        "the question: {text}"
    );
    assert!(text.contains("Keep it"), "{text}");
    assert!(!text.contains("Cancel"), "in place of the buttons: {text}");
    let cell = screen(&app).cell(buttons[0].x + 1, row).clone();
    assert_eq!(cell.style.fg, app.view.theme.error, "its Delete is red");
    assert_eq!(kept(root).len(), 3, "nothing removed by asking");

    // Keep it: the foot as it was, the dialog open, nothing changed.
    press_foot(&mut app, Foot::Keep);
    let (buttons, row) = foot(&app);
    assert_eq!(buttons[0].foot, Foot::Delete, "the foot back");
    assert!(screen(&app).row_text(row).contains("Cancel"));
    assert!(app.test_todo_form().is_some(), "still open");
    assert_eq!(kept(root).len(), 3, "nothing removed");

    // Delete: removed, closed, and said.
    press_foot(&mut app, Foot::Delete);
    press_foot(&mut app, Foot::Remove);
    assert!(
        matches!(app.view.overlay, Overlay::None) && app.test_todo_form().is_none(),
        "closed"
    );
    assert_eq!(app.todo_message(), "Deleted #2");
    let text = screen(&app).text();
    assert!(
        !text.contains("Write the notes"),
        "gone from the list:\n{text}"
    );
    assert!(text.contains("Deleted #2"), "on the status bar:\n{text}");

    // The same as the list's Remove: the same log in another workspace, its row removed
    // from the right-click menu, holds the same.
    let other = tempfile::tempdir().unwrap();
    seed(other.path());
    let mut by_menu = App::new(other.path().to_path_buf(), (160, 30));
    by_menu.run(Command::ShowTodos);
    let area = by_menu.todo_test_area();
    let y = row_of(&screen(&by_menu), "Write the notes");
    by_menu.handle(Event::Mouse(MouseEvent {
        kind: cellix_input::MouseKind::Right,
        x: area.x + 5,
        y,
        fine_x: (area.x + 5) as f32 + 0.5,
        fine_y: y as f32 + 0.5,
        mods: Mods::default(),
    }));
    press_words(&mut by_menu, "Remove");
    assert_eq!(kept(root), kept(other.path()), "Delete and Remove agree");
}

/// A parent's question counts its sub-tasks, and Delete takes them with it, as Remove does.
#[test]
fn a_parents_delete_counts_its_sub_tasks_and_takes_them() {
    use super::todos_form::Foot;
    let (dir, mut app) = seeded();
    let root = dir.path();
    open_row(&mut app, "Fix the order");
    press_foot(&mut app, Foot::Delete);
    let (_, row) = foot(&app);
    // Where there's room it says who loses them; on this narrow foot of cells, "everyone".
    let form = app.test_todo_form().expect("task dialog");
    assert_eq!(
        app.todo_form_question(&form, 100.0),
        "Delete #1 and its 3 sub-tasks for you and every agent?"
    );
    let text = screen(&app).row_text(row);
    assert!(
        text.contains("Delete #1 and its 3 sub-tasks for everyone?"),
        "{text}"
    );
    press_foot(&mut app, Foot::Remove);
    assert!(matches!(app.view.overlay, Overlay::None));
    assert!(app.test_todo_form().is_none());
    assert_eq!(
        app.route
            .window(|w| w.said.clone().unwrap_or_default())
            .unwrap_or_else(|| app.message.borrow().clone()),
        "Deleted #1 and its 3 sub-tasks"
    );
    let left: Vec<String> = kept(root).into_iter().map(|(_, text)| text).collect();
    for gone in [
        "Fix the order",
        "Read the sort",
        "Swap the lists",
        "Run the tests",
    ] {
        assert!(!left.iter().any(|text| text == gone), "{gone}: {left:?}");
    }
    assert_eq!(left.len(), 4, "the rest stay: {left:?}");
}

/// A to-do an agent removed while its dialog was open is said so and the dialog closes: before
/// the question or after it, nothing else is removed in its place.
#[test]
fn a_to_do_removed_meanwhile_is_never_deleted_for_another() {
    use super::todos_form::Foot;
    for when in ["before asking", "after asking"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        todos::add(root, "A first", "you", "you", None, "").unwrap();
        let b = todos::add(root, "B second", "you", "you", None, "").unwrap();
        todos::add(root, "C third", "you", "you", None, "").unwrap();
        let mut app = App::new(root.to_path_buf(), (160, 30));
        app.run(Command::ShowTodos);
        open_row(&mut app, "B second");
        if when == "after asking" {
            press_foot(&mut app, Foot::Delete);
            assert!(screen(&app).text().contains("Delete #2"), "{when}");
        }
        // An agent removes B, and adds one, which takes a number of its own.
        todos::remove(root, &b).unwrap();
        todos::add(root, "D fourth", "Codex", "codex:s2", None, "").unwrap();
        let before = kept(root);
        if when == "after asking" {
            press_foot(&mut app, Foot::Remove);
        } else {
            press_foot(&mut app, Foot::Delete);
        }
        assert!(
            matches!(app.view.overlay, Overlay::None) && app.test_todo_form().is_none(),
            "{when}: closed"
        );
        assert!(
            app.route
                .window(|w| w.said.clone().unwrap_or_default())
                .unwrap_or_else(|| app.message.borrow().clone())
                .contains("removed meanwhile"),
            "{when}: {}",
            app.message.borrow()
        );
        assert_eq!(kept(root), before, "{when}: nothing else removed");
    }
}

/// The keyboard reaches Delete by Tab, after the priority, as the other buttons; Enter asks,
/// with Keep it in front, Enter there keeps it, and Esc does too, leaving the dialog open.
/// Left to the question's Delete and Enter removes it.
#[test]
fn the_keyboard_reaches_delete_and_answers_its_question() {
    use super::todos_form::{FOOT, Foot};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    todos::add(root, "Write the notes", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    let path = root.join("notes.txt");
    std::fs::write(&path, "one").unwrap();
    app.open(&path).unwrap();
    assert!(screen(&app).cursor.is_some());
    app.run(Command::ShowTodos);
    open_row(&mut app, "Fix the sort");
    let at = |app: &App| match &app.test_todo_form() {
        Some(form) => (form.field, form.button, form.asking),
        _ => panic!("the dialog: {}", screen(app).text()),
    };
    // The title, the description, its toolbar, the priority, then Delete.
    for _ in 0..4 {
        key(&mut app, Key::Tab);
    }
    assert_eq!(at(&app), (FOOT, 0, None), "Delete has the keyboard");
    let (buttons, row) = foot(&app);
    assert_eq!(buttons[0].foot, Foot::Delete);
    // Where there are only cells, the one with the keyboard is underlined.
    let cell = screen(&app).cell(buttons[0].x, row).clone();
    assert!(cell.style.underline, "Delete shows it has the keyboard");
    // Tab goes on to Cancel and Save, and round to the title.
    key(&mut app, Key::Tab);
    assert_eq!(at(&app), (FOOT, 1, None));
    key(&mut app, Key::Tab);
    assert_eq!(at(&app), (FOOT, 2, None));
    // Then Give's words and its ▾.
    key(&mut app, Key::Tab);
    assert_eq!(at(&app), (FOOT, 3, None));
    key(&mut app, Key::Tab);
    assert_eq!(at(&app), (FOOT, 4, None));
    key(&mut app, Key::Tab);
    assert_eq!(at(&app).0, super::todos_form::TITLE);
    for _ in 0..5 {
        key(&mut app, Key::BackTab);
    }
    assert_eq!(at(&app), (FOOT, 0, None), "and back by Shift+Tab");

    // Enter asks, and Keep it, the safe answer, has the keyboard.
    key(&mut app, Key::Enter);
    assert_eq!(at(&app), (FOOT, 1, Some(0)));
    let (buttons, row) = foot(&app);
    assert_eq!(buttons[1].foot, Foot::Keep);
    let cell = screen(&app).cell(buttons[1].x + 1, row).clone();
    assert!(cell.style.underline, "Keep it has the keyboard");
    let grid = screen(&app);
    assert!(
        grid.cursor.is_none() && grid.caret.is_none(),
        "no editor caret behind the question"
    );
    key(&mut app, Key::Enter);
    assert_eq!(at(&app), (FOOT, 0, None), "kept, back on Delete");
    assert_eq!(kept(root).len(), 2);
    // Esc while it asks keeps it too, and leaves the dialog open.
    key(&mut app, Key::Enter);
    key(&mut app, Key::Esc);
    assert_eq!(at(&app), (FOOT, 0, None), "Esc keeps it");
    assert_eq!(kept(root).len(), 2);
    // Typing while it asks writes nothing anywhere.
    key(&mut app, Key::Enter);
    typed(&mut app, "x");
    assert_eq!(at(&app), (FOOT, 1, Some(0)));
    // Left to its Delete, and Enter removes it.
    key(&mut app, Key::Left);
    assert_eq!(at(&app), (FOOT, 0, Some(0)));
    assert!(
        screen(&app).text().contains("Keep it"),
        "show the question before answering"
    );
    key(&mut app, Key::Enter);
    assert!(
        matches!(app.view.overlay, Overlay::None) && app.test_todo_form().is_none(),
        "deleted and closed"
    );
    assert_eq!(kept(root), vec![(2, "Write the notes".to_string())]);
}

/// A narrow dialog keeps all three of the foot's buttons, and the question's two, apart and
/// inside it, on cells and on pixels: Delete still shows, its words shorter where it must,
/// and the question is cut short from its end before the buttons are.
#[test]
fn a_narrow_to_do_dialog_keeps_every_foot_button() {
    use super::todos_form::{Foot, FootButton};
    let dir = tempfile::tempdir().unwrap();
    let parent = todos::add(dir.path(), "Write the notes", "you", "you", None, "").unwrap();
    for n in 0..12 {
        let text = format!("Step {n}");
        todos::add(dir.path(), &text, "you", "you", Some(&parent), "").unwrap();
    }
    for pixels in [false, true] {
        for width in [30, 40, 58, 160] {
            let says = format!("{width} columns, pixels {pixels}");
            let mut app = App::new(dir.path().to_path_buf(), (width, 34));
            if pixels {
                app.set_measure(Rc::new(FontMeasure::new(17, 37)));
            }
            app.run(Command::ShowTodos);
            open_first_task(&mut app);
            let inside = |app: &App, buttons: &[FootButton]| {
                let Some(form) = &app.test_todo_form() else {
                    panic!("the dialog");
                };
                let area = app.todo_form_area(form);
                let mut edge = area.x + 2;
                for button in buttons {
                    // Give's ▾ stands against its words, as one button.
                    let want = if button.foot == Foot::GiveMenu {
                        edge - 2
                    } else {
                        edge
                    };
                    assert!(button.x >= want, "{says}: apart: {buttons:?}");
                    edge = button.x + button.cells.chars().count() as u16 + 2;
                }
                assert!(edge - 2 <= area.right() - 2, "{says}: inside: {buttons:?}");
            };
            let (buttons, row) = foot(&app);
            let feet: Vec<Foot> = buttons.iter().map(|button| button.foot).collect();
            // Give where the foot has room for it; the list's row has it where not.
            assert_eq!(
                feet[..3],
                [Foot::Delete, Foot::Cancel, Foot::Save],
                "{says}"
            );
            if width >= 58 {
                assert_eq!(feet[3..], [Foot::Give, Foot::GiveMenu], "{says}");
            }
            inside(&app, &buttons);
            if !pixels {
                let text = screen(&app).row_text(row);
                assert!(text.contains("Del"), "{says}: {text}");
                assert!(
                    text.contains("[Cancel]") && text.contains("[Save]"),
                    "{says}: {text}"
                );
            }
            // The question: its two buttons whole, and the question as much as fits.
            press_foot(&mut app, Foot::Delete);
            let (buttons, row) = foot(&app);
            let feet: Vec<Foot> = buttons.iter().map(|button| button.foot).collect();
            assert_eq!(feet, [Foot::Remove, Foot::Keep], "{says}");
            inside(&app, &buttons);
            let Some(form) = &app.test_todo_form() else {
                unreachable!()
            };
            let room = f32::from(buttons[0].x) - f32::from(app.todo_form_area(form).x + 4);
            let question = app.todo_form_question(form, room);
            assert!(question.starts_with("Delete #1"), "{says}: {question}");
            if width >= 58 {
                assert!(question.contains("12 sub-tasks"), "{says}: {question}");
            }
            if !pixels {
                let text = screen(&app).row_text(row);
                assert!(
                    text.contains("[Delete]") && text.contains("[Keep it]"),
                    "{says}: {text}"
                );
                // At 30 columns the question has five; from 40 its number shows.
                if width >= 40 {
                    assert!(text.contains("Delete #1"), "{says}: {text}");
                }
            }
            // Each still answers a press: Keep it puts the foot back.
            press_foot(&mut app, Foot::Keep);
            assert!(app.test_todo_form().is_some(), "{says}");
            assert_eq!(foot(&app).0[0].foot, Foot::Delete, "{says}");
        }
    }
    let mut app = App::new(dir.path().to_path_buf(), (30, 34));
    app.run(Command::ShowTodos);
    open_first_task(&mut app);
    press_foot(&mut app, Foot::Delete);
    press_foot(&mut app, Foot::Remove);
    assert!(
        todos::list(dir.path()).is_empty(),
        "the narrowest still deletes"
    );
}

#[test]
fn the_heading_menu_clears_the_first_lines_descenders() {
    use cellix_render::{RegionKind, UNIT};
    let (_dir, mut app) = seeded();
    app.set_measure(Rc::new(FontMeasure::new(19, 56).with_type_row(40)));
    let row = row_of(&screen(&app), "+ Add a To-do");
    let left = app.todo_test_area().x;
    click(&mut app, left + 5, row);
    key(&mut app, Key::Tab);
    typed(&mut app, "The lists disagree");
    let Some(form) = &app.test_todo_form() else {
        panic!("new to-do")
    };
    let first = app.todo_form_text(form).y as f32 - app.todo_form_lifts().0;
    key(&mut app, Key::Tab);
    key(&mut app, Key::Enter);
    let grid = screen(&app);
    let top = grid
        .regions()
        .iter()
        .find(|r| r.kind == RegionKind::Menu)
        .expect("heading menu")
        .bounds
        .y;
    assert!(
        (top - cellix_render::units(first + 1.)).abs() <= 1,
        "panel at {}, first line starts at {first}",
        top as f32 / UNIT as f32
    );
}

/// Three to-dos of the person's, A over B over C, in a list drawn once.
fn three(setup: impl FnOnce(&mut App, &std::path::Path)) -> (TempDir, App, [String; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ids = ["A first", "B second", "C third"]
        .map(|words| todos::add(root, words, "you", "you", None, "").unwrap());
    let mut app = App::new(root.to_path_buf(), (160, 30));
    // Offer agents before the first snapshot. A window refreshes its
    // choices on a timer and the first press may precede the next refresh.
    setup(&mut app, root);
    app.run(Command::ShowTodos);
    (dir, app, ids)
}

/// The column of `row` where a press finds `want`.
fn hit_column(app: &App, row: u16, want: fn(crate::todos::Hit) -> bool) -> u16 {
    if let Some(column) = app.route.window(|w| {
        let area = w.layout().tree?;
        let view = w.todo_view()?;
        (area.x..area.right()).find(|x| {
            view.hit(area, *x, row, &*app.view.measure)
                .is_some_and(want)
        })
    }) {
        return column.unwrap_or_else(|| panic!("nothing to press on row {row}"));
    }
    let area = app.todo_test_area();
    (area.x..area.right())
        .find(|x| {
            app.todos
                .hit(area, *x, row, &*app.view.measure)
                .is_some_and(want)
        })
        .unwrap_or_else(|| panic!("nothing to press on row {row}"))
}

/// A stand-in agent that says it's up and echoes each line typed into it.
#[cfg(unix)]
const ECHO: &str = "#!/bin/sh\nprintf 'fake agent up\\n'\n\
    while IFS= read -r line; do printf 'got: %s\\n' \"$line\"; done\n";

/// Claude Code as if installed, run as a stand-in that echoes: Give, the row's button, gives
/// to a new one of it.
#[cfg(unix)]
fn with_agent(app: &mut App, dir: &std::path::Path) {
    app.agents.pretend_installed(&["claude"]);
    let file = dir.join("echo-agent");
    crate::test_program::write_program(&file, ECHO).unwrap();
    app.agent_program = Some(file.display().to_string());
    // Give's words come from the agents, as the app finds them after an event.
    app.handle(mouse(cellix_input::MouseKind::Move, 0, 0));
}

/// The pointer on `row` of the list, where its ×, + and Give are drawn, and the list drawn so.
fn point_at(app: &mut App, row: u16) {
    let area = app.todo_test_area();
    app.handle(mouse(cellix_input::MouseKind::Move, area.x + 5, row));
    screen(app);
}

fn titles(root: &std::path::Path) -> Vec<(String, State)> {
    todos::list(root)
        .iter()
        .map(|item| (item.text.clone(), item.state))
        .collect()
}

/// An agent changes the list after it was drawn and before a press on it arrives: the press
/// was meant for the to-do the person saw on its row, and acts on no other. Nothing is done,
/// the person is told, and the list as it is now is drawn, where a press acts again.
#[cfg(unix)]
#[test]
fn a_press_acts_only_on_the_to_do_its_row_showed() {
    use crate::todos::Hit;
    let (dir, mut app, [a, ..]) = three(with_agent);
    let root = dir.path();
    let grid = screen(&app);
    let b_row = row_of(&grid, "B second");
    point_at(&mut app, b_row);
    let remove = hit_column(&app, b_row, |h| matches!(h, Hit::Remove { .. }));
    let tick = hit_column(&app, b_row, |h| matches!(h, Hit::Box { .. }));

    // A goes, as the app reads at its next tick: C stands on B's row before it's drawn.
    todos::remove(root, &a).unwrap();
    app.todos.reload(root);
    click(&mut app, remove, b_row);
    let left = titles(root);
    assert!(
        left.iter().any(|(t, _)| t == "B second") && left.iter().any(|(t, _)| t == "C third"),
        "a press on B's × removed another: {left:?}"
    );
    assert!(
        app.todo_message().contains("nothing was done"),
        "said: {:?}",
        app.todo_message()
    );
    let grid = screen(&app);
    assert_eq!(
        row_of(&grid, "C third"),
        b_row,
        "the list drawn as it is now"
    );

    // An agent starts one: IN PROGRESS comes in over the rest, and the row a tick was
    // meant for shows another.
    let grid = screen(&app);
    let b_row = row_of(&grid, "B second");
    let run = todos::add(root, "Run the build", "Codex", "codex:s2", None, "").unwrap();
    todos::set(root, &run, State::Doing).unwrap();
    app.todos.reload(root);
    click(&mut app, tick, b_row);
    assert!(
        titles(root).iter().all(|(_, state)| *state != State::Done),
        "a tick meant for B ticked another: {:?}",
        titles(root)
    );

    // Give, on a row now showing another: nothing is given.
    let grid = screen(&app);
    let c_row = row_of(&grid, "C third");
    point_at(&mut app, c_row);
    let give = hit_column(&app, c_row, |h| matches!(h, Hit::Give { .. }));
    let b = todos::find(&todos::list(root), "B second")
        .unwrap()
        .id
        .clone();
    todos::remove(root, &b).unwrap();
    todos::add(root, "D fourth", "you", "you", None, "").unwrap();
    app.todos.reload(root);
    click(&mut app, give, c_row);
    assert!(
        app.dock.sessions.is_empty(),
        "Give pressed for a row that moved"
    );

    // Drawn afresh, the row shows what a press acts on, and it does.
    let grid = screen(&app);
    let c_row = row_of(&grid, "C third");
    point_at(&mut app, c_row);
    let remove = hit_column(&app, c_row, |h| matches!(h, Hit::Remove { .. }));
    click(&mut app, remove, c_row);
    let left = titles(root);
    assert!(!left.iter().any(|(t, _)| t == "C third"), "{left:?}");
    assert!(left.iter().any(|(t, _)| t == "D fourth"), "{left:?}");
}

/// A row that came to show another to-do 100 ms before a press doesn't take a press that
/// ticks, removes or gives it: the person has had no time to see the change. Once it has
/// stood `DIALOG_ARM`, it does; a press that only opens something is taken at once.
#[test]
fn a_row_that_moved_just_before_a_press_takes_it_only_once_it_has_stood() {
    use crate::todos::Hit;
    let (dir, mut app, [a, ..]) = three(|_, _| {});
    let root = dir.path();
    app.arm_dialogs();
    let clock = app.stop_clock();
    let grid = screen(&app);
    let b_row = row_of(&grid, "B second");
    point_at(&mut app, b_row);
    clock.advance(super::DIALOG_ARM);
    screen(&app);

    // A goes and the list is drawn: C now on B's row, for 100 ms.
    todos::remove(root, &a).unwrap();
    app.todos.reload(root);
    let grid = screen(&app);
    assert_eq!(row_of(&grid, "C third"), b_row);
    clock.advance(std::time::Duration::from_millis(100));
    let remove = hit_column(&app, b_row, |h| matches!(h, Hit::Remove { .. }));
    let tick = hit_column(&app, b_row, |h| matches!(h, Hit::Box { .. }));
    click(&mut app, remove, b_row);
    click(&mut app, tick, b_row);
    assert_eq!(
        titles(root),
        vec![
            ("B second".to_string(), State::Todo),
            ("C third".to_string(), State::Todo)
        ],
        "a row 100 ms old took a press"
    );
    assert!(
        app.todo_message().contains("just changed"),
        "said: {:?}",
        app.todo_message()
    );
    // Its words open its dialog at once: that loses nothing.
    let words = hit_column(&app, b_row, |h| matches!(h, Hit::Words { .. }));
    click(&mut app, words, b_row);
    assert!(
        matches!(app.test_todo_form(), Some(form) if form.title.text() == "C third"),
        "the words open what the row shows"
    );
    key(&mut app, Key::Esc);
    assert!(app.test_todo_form().is_none());

    // Once it has stood, the × takes C.
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    click(&mut app, remove, b_row);
    assert_eq!(titles(root), vec![("B second".to_string(), State::Todo)]);
}

/// Clear done takes the done to-dos its fold stood for in the list the person saw, and one
/// finished since, which they haven't seen go under it, stays.
#[test]
fn clear_done_takes_only_the_done_to_dos_that_were_seen() {
    use crate::todos::Hit;
    let (dir, mut app, [a, ..]) = three(|_, _| {});
    let root = dir.path();
    todos::set(root, &a, State::Done).unwrap();
    app.todos.reload(root);
    // Clear done stands on the fold while the done to-dos are shown under it.
    open_fold(&mut app, "Show 1 done");
    let grid = screen(&app);
    let fold = row_of(&grid, "Hide 1 done");
    let clear = hit_column(&app, fold, |h| matches!(h, Hit::Clear));
    // An agent finishes one of its own as the press is on its way.
    let late = todos::add(root, "Late one", "Codex", "codex:s2", None, "").unwrap();
    todos::set(root, &late, State::Done).unwrap();
    app.todos.reload(root);
    click(&mut app, clear, fold);
    let left = titles(root);
    assert!(!left.iter().any(|(t, _)| t == "A first"), "{left:?}");
    assert!(
        left.contains(&("Late one".to_string(), State::Done)),
        "one finished since went too: {left:?}"
    );
}

/// What a press doesn't act by may change under it: a sub-task ticked beside another changes
/// its parent's progress, and a press on the other's box still ticks it.
#[test]
fn a_change_a_press_doesnt_act_by_doesnt_refuse_it() {
    use crate::todos::Hit;
    let (dir, mut app) = parented();
    let root = dir.path();
    let id = |words: &str| todos::find(&todos::list(root), words).unwrap().id.clone();
    let parent = id("Ship the release");
    todos::add(root, "Tidy the docs", "you", "you", Some(&parent), "").unwrap();
    // Finished after it, so the one that goes under the parent's fold moves no row up to it.
    todos::add(root, "Close the milestone", "you", "you", Some(&parent), "").unwrap();
    app.todos.reload(root);
    let grid = screen(&app);
    let docs = row_of(&grid, "Tidy the docs");
    let tick = hit_column(&app, docs, |h| matches!(h, Hit::Box { .. }));
    let ship = row_of(&grid, "Ship the release");
    let words = hit_column(&app, ship, |h| matches!(h, Hit::Words { .. }));
    todos::set(root, &id("Close the milestone"), State::Done).unwrap();
    app.todos.reload(root);
    // Not drawn since: the press was made on what the earlier frame showed, and the row there
    // is still the same to-do, though its parent's progress changed.
    let area = app.todo_test_area();
    let now = app.todos.row_seen(area, docs).unwrap();
    assert_eq!(
        now.id(),
        Some(id("Tidy the docs").as_str()),
        "the row stays"
    );
    // The parent's own row shows its progress, 1 of 4 then 2 of 4: its words still open it.
    click(&mut app, words, ship);
    let parent_id = parent.clone();
    assert!(
        matches!(app.test_todo_form(), Some(form) if form.id.as_deref() == Some(parent_id.as_str())),
        "said {:?}",
        app.todo_message()
    );
    key(&mut app, Key::Esc);
    assert!(app.test_todo_form().is_none());
    click(&mut app, tick, docs);
    assert!(
        titles(root).contains(&("Tidy the docs".to_string(), State::Done)),
        "{:?}, said {:?}",
        titles(root),
        app.todo_message()
    );
}

/// A press acts only on a button the frame shown had: the × and Give are drawn on the row
/// under the pointer, so a press on their place before the pointer has been shown there takes
/// nothing, and the next, once they're drawn, does.
#[cfg(unix)]
#[test]
fn a_button_not_in_the_frame_shown_takes_no_press() {
    use crate::todos::Hit;
    let (dir, mut app, _) = three(with_agent);
    let root = dir.path();
    let grid = screen(&app);
    let b_row = row_of(&grid, "B second");
    let remove = hit_column(&app, b_row, |h| matches!(h, Hit::Remove { .. }));
    let give = hit_column(&app, b_row, |h| matches!(h, Hit::Give { .. }));
    // Drawn with no pointer on it: neither the × nor Give was there to press.
    click(&mut app, remove, b_row);
    assert!(
        titles(root).iter().any(|(t, _)| t == "B second"),
        "an undrawn × removed B"
    );
    assert!(
        app.todo_message().contains("wasn't showing"),
        "said: {:?}",
        app.todo_message()
    );
    click(&mut app, give, b_row);
    assert!(app.dock.sessions.is_empty(), "an undrawn Give gave B");
    // Drawn under the pointer, both take a press.
    point_at(&mut app, b_row);
    click(&mut app, remove, b_row);
    assert!(!titles(root).iter().any(|(t, _)| t == "B second"));
    let grid = screen(&app);
    let c_row = row_of(&grid, "C third");
    point_at(&mut app, c_row);
    let give = hit_column(&app, c_row, |h| matches!(h, Hit::Give { .. }));
    click(&mut app, give, c_row);
    assert_eq!(
        app.dock.sessions.len(),
        1,
        "Give, drawn, gives; said {:?}",
        app.todo_message()
    );
    assert!(titles(root).contains(&("C third".to_string(), State::Doing)));
}

/// A row that left the window and came back has stood there only since it came back: the
/// × and Give wait `DIALOG_ARM` again.
#[cfg(unix)]
#[test]
fn a_row_that_left_the_window_and_came_back_waits_again() {
    use crate::todos::Hit;
    let (dir, mut app, _) = three(with_agent);
    let root = dir.path();
    app.arm_dialogs();
    let clock = app.stop_clock();
    let grid = screen(&app);
    let b_row = row_of(&grid, "B second");
    point_at(&mut app, b_row);
    clock.advance(super::DIALOG_ARM);
    point_at(&mut app, b_row);
    let remove = hit_column(&app, b_row, |h| matches!(h, Hit::Remove { .. }));
    let give = hit_column(&app, b_row, |h| matches!(h, Hit::Give { .. }));
    // Away to the outline and back: the list is drawn anew, B on its row again.
    app.run(Command::ShowOutline);
    screen(&app);
    app.run(Command::ShowTodos);
    point_at(&mut app, b_row);
    assert_eq!(row_of(&screen(&app), "B second"), b_row);
    clock.advance(std::time::Duration::from_millis(100));
    click(&mut app, give, b_row);
    assert!(
        app.dock.sessions.is_empty(),
        "Give took a press 100 ms after its row came back"
    );
    click(&mut app, remove, b_row);
    assert!(
        titles(root).iter().any(|(t, _)| t == "B second"),
        "the × took a press 100 ms after its row came back"
    );
    // Once it has stood, the × takes B; then Give, once C's row has stood, gives C.
    clock.advance(super::DIALOG_ARM);
    point_at(&mut app, b_row);
    click(&mut app, remove, b_row);
    assert!(
        !titles(root).iter().any(|(t, _)| t == "B second"),
        "said {:?}",
        app.todo_message()
    );
    let grid = screen(&app);
    let c_row = row_of(&grid, "C third");
    point_at(&mut app, c_row);
    clock.advance(super::DIALOG_ARM);
    point_at(&mut app, c_row);
    let give = hit_column(&app, c_row, |h| matches!(h, Hit::Give { .. }));
    click(&mut app, give, c_row);
    assert_eq!(app.dock.sessions.len(), 1, "said {:?}", app.todo_message());
}

/// An open parent with two of its four sub-tasks finished, and one finished to-do of its own.
fn half_done() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = todos::add(root, "Ship the release", "you", "you", None, "").unwrap();
    for (words, finished) in [
        ("Write the notes", true),
        ("Run the checks", false),
        ("Tag the build", true),
        ("Sign the binaries", false),
    ] {
        let id = todos::add(root, words, "you", "you", Some(&parent), "").unwrap();
        if finished {
            todos::set(root, &id, State::Done).unwrap();
        }
    }
    let old = todos::add(root, "Read old tests", "you", "you", None, "").unwrap();
    todos::set(root, &old, State::Done).unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    (dir, app)
}

/// The column `words` start at on `row`.
fn open_fold(app: &mut App, label: &str) {
    let grid = screen(app);
    let at = row_of(&grid, label);
    click(app, words_at(&grid, at, label) + 1, at);
}

fn words_at(grid: &Grid, row: u16, words: &str) -> u16 {
    let text = grid.row_text(row);
    let at = text
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} isn't on row {row}: {text}"));
    text[..at].chars().count() as u16
}

/// Where there are pictures the chip's elbow reaches the chip, as a sub-task's reaches its
/// box, rather than stopping at a box's place with no box there (0.39.2, ui-expert).
#[test]
fn a_parents_chip_is_joined_to_its_tree() {
    let (_dir, mut app) = half_done();
    app.set_measure(Rc::new(FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let chip = row_of(&grid, "Show 2 done");
    let middle = cellix_render::units(chip as f32 + 0.5);
    let left = grid
        .paint
        .iter()
        .find_map(|paint| match paint {
            Paint::Panel { bounds, .. } if bounds.y < middle && middle < bounds.y + bounds.h => {
                Some(bounds.x)
            }
            _ => None,
        })
        .expect("the chip is painted on its row");
    let reach = grid
        .paint
        .iter()
        .filter_map(|paint| match paint {
            Paint::Hairline { bounds, .. } if bounds.h == 0 && bounds.y == middle => {
                Some(bounds.x + bounds.w)
            }
            _ => None,
        })
        .max()
        .expect("an elbow across to the chip");
    assert!(
        reach <= left && left - reach <= cellix_render::units(0.1),
        "the elbow ends at {reach}, the chip starts at {left}"
    );
}

/// Under an open parent what's left shows, and its finished sub-tasks fold under a chip of
/// their own after them, one level in, closed at first, as finished to-dos do under the
/// list's: the parent keeps its count. A press opens and closes it, and it stays as it was
/// left while Cellix runs.
#[test]
fn an_open_parents_finished_sub_tasks_fold_under_their_own_chip() {
    let (_dir, mut app) = half_done();
    let grid = screen(&app);
    let text = grid.text();
    for words in ["Run the checks", "Sign the bin", "Show 1 done"] {
        assert!(text.contains(words), "{words:?}:\n{text}");
    }
    for words in ["Write the notes", "Tag the build"] {
        assert!(!text.contains(words), "{words:?} shows:\n{text}");
    }
    assert!(
        grid.row_text(row_of(&grid, "Ship the release"))
            .contains("2/4"),
        "the parent keeps its count: {}",
        grid.row_text(row_of(&grid, "Ship the release"))
    );
    let chip = row_of(&grid, "Show 2 done");
    assert_eq!(
        chip,
        row_of(&grid, "Sign the bin") + 1,
        "after the open ones:\n{text}"
    );
    let top = row_of(&grid, "Show 1 done");
    assert!(
        words_at(&grid, chip, "Show 2 done") > words_at(&grid, top, "Show 1 done"),
        "one level in:\n{text}"
    );

    // Opened, its finished sub-tasks come out under it; closed, they fold away again.
    click(&mut app, words_at(&grid, chip, "Show 2 done") + 1, chip);
    let grid = screen(&app);
    let text = grid.text();
    let hide = row_of(&grid, "Hide 2 done");
    for words in ["Write the notes", "Tag the build"] {
        assert!(row_of(&grid, words) > hide, "{words:?} under it:\n{text}");
    }
    assert!(!grid.row_text(hide).contains("Clear"), "no Clear done here");

    // As it was left, after the view is away and back.
    app.run(Command::ShowOutline);
    screen(&app);
    app.run(Command::ShowTodos);
    let grid = screen(&app);
    assert!(grid.text().contains("Tag the build"), "{}", grid.text());
    let hide = row_of(&grid, "Hide 2 done");
    click(&mut app, words_at(&grid, hide, "Hide 2 done") + 1, hide);
    let text = screen(&app).text();
    assert!(
        !text.contains("Tag the build") && text.contains("Show 2 done"),
        "{text}"
    );
}

/// Clear done keeps its rule: it takes the finished to-dos, and no finished sub-task of a
/// parent still open, shown under its fold or not.
#[test]
fn clear_done_takes_no_finished_sub_task_of_an_open_parent() {
    use crate::todos::Hit;
    let (dir, mut app) = half_done();
    let root = dir.path();
    open_fold(&mut app, "Show 1 done");
    let grid = screen(&app);
    let chip = row_of(&grid, "Show 2 done");
    click(&mut app, words_at(&grid, chip, "Show 2 done") + 1, chip);
    let grid = screen(&app);
    let fold = row_of(&grid, "Hide 1 done");
    let clear = hit_column(&app, fold, |h| matches!(h, Hit::Clear));
    click(&mut app, clear, fold);
    let left = titles(root);
    assert!(!left.iter().any(|(t, _)| t == "Read old tests"), "{left:?}");
    for words in ["Write the notes", "Tag the build"] {
        assert!(
            left.iter().any(|(t, _)| t == words),
            "{words:?} went: {left:?}"
        );
    }
}

/// The chip's row is kept as drawn, as every row is: a press on it where an agent's change
/// put something else there opens nothing.
#[test]
fn a_parents_chip_takes_a_press_only_where_it_was_drawn() {
    let (dir, mut app) = half_done();
    let root = dir.path();
    let grid = screen(&app);
    let chip = row_of(&grid, "Show 2 done");
    let x = words_at(&grid, chip, "Show 2 done") + 1;
    // A sub-task added under the parent: the chip moves down a row, a to-do on its place.
    let parent = todos::find(&todos::list(root), "Ship the release")
        .unwrap()
        .id
        .clone();
    todos::add(root, "Notarise it", "Codex", "codex:s2", Some(&parent), "").unwrap();
    app.todos.reload(root);
    click(&mut app, x, chip);
    assert!(
        app.todos.children_done_open.is_empty(),
        "opened from another row"
    );
    let grid = screen(&app);
    assert!(!grid.text().contains("Tag the build"), "{}", grid.text());
    let chip = row_of(&grid, "Show 2 done");
    click(&mut app, words_at(&grid, chip, "Show 2 done") + 1, chip);
    assert!(screen(&app).text().contains("Tag the build"));
}

#[test]
fn a_description_edit_preserves_an_owner_changed_in_another_window() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = todos::add(root, "Fix the sort", "you", "you", None, "").unwrap();
    let mut app = App::new(root.to_path_buf(), (160, 30));
    app.run(Command::ShowTodos);
    open_row(&mut app, "Fix the sort");
    key(&mut app, Key::Tab);
    typed(&mut app, "Sort by name.");
    todos::own(root, &id, "Another agent").unwrap();
    ctrl_enter(&mut app);
    let list = todos::list(root);
    assert_eq!(list[0].owner, "Another agent");
    assert_eq!(list[0].description, "Sort by name.");
    assert!(app.test_todo_form().is_none());
}

fn task_with_description(words: &str) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (160, 40));
    app.run(Command::ShowTodos);
    let area = app.todo_test_area();
    let add = row_of(&screen(&app), "+ Add a To-do");
    click(&mut app, area.x + 5, add);
    typed(&mut app, "Plan the release");
    key(&mut app, Key::Tab);
    typed(&mut app, words);
    (dir, app)
}

#[test]
fn todo_toolbar_sizes_a_table_and_inserts_a_selected_diagram_template() {
    use crate::toolbar::Tool;
    let (_dir, mut app) = task_with_description("Plan");
    press_tool(&mut app, Tool::Table);
    key(&mut app, Key::Down);
    key(&mut app, Key::Right);
    assert!(screen(&app).text().contains("4 rows, 4 columns"));
    key(&mut app, Key::Enter);
    assert_eq!(
        description(&app),
        format!("Plan\n\n{}", cellix_doc::table::new_table(4, 4))
    );
    typed(&mut app, "Action");
    assert!(description(&app).contains("| Action "));
    let before = description(&app);
    press_tool(&mut app, Tool::Diagram);
    let (name, language, source) = cellix_doc::diagram::TEMPLATES[2];
    press_words(&mut app, name);
    assert!(description(&app).contains(&format!("```{language}\n{source}\n```")));
    ctrl(&mut app, 'z');
    assert_eq!(description(&app), before);
}

#[test]
fn todo_toolbar_inserts_a_formula_around_the_selection_and_escape_keeps_the_draft() {
    use crate::toolbar::Tool;
    let (_dir, mut app) = task_with_description("42");
    ctrl(&mut app, 'a');
    press_tool(&mut app, Tool::Math);
    assert!(screen(&app).text().contains("Fraction"));
    key(&mut app, Key::Right);
    assert!(screen(&app).text().contains("Square root"));
    key(&mut app, Key::Enter);
    assert_eq!(description(&app), r"$\sqrt{42}$");
    press_tool(&mut app, Tool::Math);
    key(&mut app, Key::Down);
    assert!(screen(&app).text().contains("Matrix"));
    key(&mut app, Key::Esc);
    assert_eq!(description(&app), r"$\sqrt{42}$");
    ctrl(&mut app, 'z');
    assert_eq!(description(&app), "42");
}

#[test]
fn todo_toolbar_selects_only_a_project_picture_or_types_a_path_into_the_task() {
    use crate::toolbar::Tool;
    let (dir, mut app) = task_with_description("Plan");
    let folder = dir.path().join("figures");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("rain map.png"), b"name only").unwrap();
    fs::write(folder.join("rain map.txt"), "not a picture").unwrap();
    press_tool(&mut app, Tool::Image);
    press_words(&mut app, "From This Project");
    let since = std::time::Instant::now();
    loop {
        app.poll();
        let text = screen(&app).text();
        if text.contains("rain map.png") {
            assert!(!text.contains("rain map.txt"));
            break;
        }
        assert!(
            since.elapsed() < std::time::Duration::from_secs(5),
            "{text}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    typed(&mut app, "rain");
    assert_eq!(description(&app), "Plan");
    key(&mut app, Key::Enter);
    assert_eq!(description(&app), "Plan\n\n![](figures/rain%20map.png)");
    typed(&mut app, "Rainfall");
    assert_eq!(
        description(&app),
        "Plan\n\n![Rainfall](figures/rain%20map.png)"
    );
    press_tool(&mut app, Tool::Image);
    press_words(&mut app, "Type a Path");
    typed(&mut app, "a (b).jpg");
    key(&mut app, Key::Enter);
    assert!(
        description(&app).ends_with("![](a%20%28b%29.jpg)"),
        "{}",
        description(&app)
    );
    assert!(!dir.path().join(".cellix/pasted").exists());
}

#[test]
fn todo_toolbar_keeps_every_typeset_formula_when_server_pictures_are_filled_in() {
    use crate::toolbar::Tool;
    let (_dir, mut app) = task_with_description("Plan");
    app.set_measure(Rc::new(FontMeasure::new(19, 56).with_type_row(40)));
    press_tool(&mut app, Tool::Math);
    let mut grid = screen(&app);
    assert!(grid.text().contains("Fraction"), "{}", grid.text());
    let symbols = |grid: &Grid| {
        grid.paint.iter().filter(|paint| {
        matches!(paint, Paint::Image { bitmap,.. } if bitmap.kind == cellix_render::Pixels::Coverage && !bitmap.pixels.is_empty())
    }).count()
    };
    let expected = crate::panels::SYMBOLS.len();
    assert_eq!(symbols(&grid), expected);
    cellix_wire::ledger::Held::new().fill(&mut grid);
    assert_eq!(symbols(&grid), expected);
}
