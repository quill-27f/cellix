//! A sidebar follows the log only while subscribed. The button pressed
//! must belong to the same task and group that stood in the visible frame.
use super::state_harness::*;
use cellix_review::todos::{self, State};
use cellix_wire::review::todos::Press;
use cellix_wire::state::{Action, Outcome, SHELL, TODOS_SINCE};

fn choose(client: &mut StateClient, command: &str) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed(command);
    client.key(Key::Enter, false);
}

fn action(client: &mut StateClient, id: u64, action: Action) {
    let out = client
        .state
        .window
        .act_on(&client.state.replica, id, action);
    client.out(out);
}

fn add(dir: &std::path::Path, text: &str, parent: Option<&str>) -> String {
    todos::add(dir, text, "you", "you", parent, "").unwrap()
}

fn tick(client: &mut StateClient, title: &str) {
    let area = client.state.window.layout().tree.unwrap();
    let y = (0..client.grid.height())
        .find(|&y| client.grid.row_text(y).contains(title))
        .unwrap_or_else(|| panic!("{title} missing from {}", text_of(&client.grid)));
    let x = (area.x..area.right())
        .find(|&x| client.grid.cell(x, y).symbol.as_str() == "☐")
        .expect("an unchecked box");
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
}

#[test]
fn the_rail_tracks_work_without_subscribing_to_task_details() {
    fn press(client: &mut StateClient, y: f32) {
        for kind in [MouseKind::Left, MouseKind::Up] {
            client.input(Input::Mouse {
                kind,
                x: 1.5,
                y,
                steps: 1,
                mods: Default::default(),
            });
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A folder beside the badge must not paint its chevron into the rail.
    for n in 0..12 {
        std::fs::create_dir(root.join(format!("project{n:02}"))).unwrap();
    }
    let id = add(root, "Finish the report", None);
    todos::set(root, &id, State::Doing).unwrap();
    let mut core = super::Core::new(
        super::App::new(dunce::canonicalize(root).unwrap(), (150, 42)),
        None,
    );
    core.step_in_window(std::time::Instant::now(), true);
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut old = StateClient::attach_at(
        &mut core,
        (150, 42),
        cellix_wire::state::TODO_BADGE_SINCE - 1,
    );
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(a.todo_patches.is_empty());
    assert_eq!(a.state.replica.todos_doing, Some(1));
    assert_eq!(old.state.replica.todos_doing, None);
    assert!(
        a.grid.row_text(10).contains("project"),
        "{}",
        text_of(&a.grid)
    );
    assert_eq!(a.grid.cell(2, 10).symbol.as_str(), "1");
    assert_eq!(a.grid.cell(3, 10).style.bg, a.grid.cell(0, 10).style.bg);
    press(&mut a, 10.5);
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(text_of(&a.grid).contains("Finish the report"));
    press(&mut a, 0.5);
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(a.state.window.todo_view().is_none());
    let patches = a.todo_patches.len();
    todos::set(root, &id, State::Done).unwrap();
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a, &mut old]);
    assert_eq!(a.state.replica.todos_doing, Some(0));
    assert_ne!(a.grid.cell(2, 10).symbol.as_str(), "1");
    assert_eq!(old.state.replica.todos_doing, None);
    assert_eq!(a.todo_patches.len(), patches);
    assert!(old.todo_patches.is_empty());
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(text_of(&a.grid).contains("Show 1 done"));
}

#[test]
fn the_rail_leaves_room_for_comments_beside_the_tasks() {
    let (dir, mut core) = two_files();
    add(dir.path(), "Run the tests", None);
    for width in [98, 100, 102] {
        let mut a = StateClient::attach(&mut core, (width, 30));
        settle(&mut core, &mut [&mut a]);
        choose(&mut a, "Show Comments");
        settle(&mut core, &mut [&mut a]);
        choose(&mut a, "Show To-dos");
        settle(&mut core, &mut [&mut a]);
        let text = text_of(&a.grid);
        assert!(
            text.contains("Run the tests") && text.contains("No comments yet"),
            "{width}: {text}"
        );
        let tree = a.state.window.layout().tree.unwrap();
        assert!(tree.w >= cellix_components::tree::LEAST_WIDTH);
        assert!(tree.x > 0, "the rail stays, as on frames: {width}");
    }
}

#[test]
fn state_todo_updates_only_the_changed_row_and_only_for_a_watching_window() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    for n in 0..16 {
        let id = add(root, &format!("Item {n}"), None);
        if n == 0 {
            todos::describe(root, &id, &"private details ".repeat(1000)).unwrap();
        }
    }
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut b = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.todo_patches.is_empty());
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.todo_patches.len(), 1);
    assert!(a.todo_patches[0].reset);
    assert_eq!(a.todo_patches[0].rows.len(), 16);
    assert!(text_of(&a.grid).contains("Item 0"));
    tick(&mut a, "Item 0");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.todo_patches.len(), 2);
    let p = &a.todo_patches[1];
    assert_eq!((p.first, p.remove, p.rows.len()), (0, 1, 1));
    assert_eq!(p.rows[0].state, State::Done);
    assert_eq!(todos::list(root)[0].state, State::Done);
    assert!(b.todo_patches.is_empty());
    choose(&mut b, "Show To-dos");
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Show 1 done");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(text_of(&a.grid).contains("Hide 1 done"));
    assert!(text_of(&b.grid).contains("Show 1 done"));
    choose(&mut a, "Toggle Sidebar");
    settle(&mut core, &mut [&mut a, &mut b]);
    add(root, "Incoming", None);
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.todo_patches.len(), 2);
    assert_eq!(b.todo_patches.len(), 2);
    let insert = &b.todo_patches[1];
    assert_eq!((insert.first, insert.remove, insert.rows.len()), (16, 0, 1));
    assert_eq!(insert.rows[0].text, "Incoming");
}

#[test]
fn state_todo_rechecks_a_group_before_ticking_even_before_the_next_poll() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    let parent = add(root, "Ship", None);
    add(root, "Sign", Some(&parent));
    let mut a = StateClient::attach(&mut core, (145, 38));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    let version = a.todo_patches[0].rows[0].version;
    add(root, "Publish", Some(&parent));
    tick(&mut a, "Ship");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("changed"))
    );
    assert!(
        todos::list(root)
            .iter()
            .all(|item| item.state == State::Todo)
    );
    assert!(text_of(&a.grid).contains("Publish"));
    tick(&mut a, "Ship");
    settle(&mut core, &mut [&mut a]);
    assert!(
        todos::list(root)
            .iter()
            .all(|item| item.effective == State::Done)
    );
    action(
        &mut a,
        SHELL,
        Action::Todo(Press::Toggle {
            id: parent,
            version,
        }),
    );
    settle(&mut core, &mut [&mut a]);
    assert!(
        todos::list(root)
            .iter()
            .all(|item| item.effective == State::Done)
    );
}

#[test]
fn state_todo_opens_the_same_parent_after_its_progress_changes() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    let parent = add(root, "Publish", None);
    let first = add(root, "Compile", Some(&parent));
    add(root, "Release", Some(&parent));
    let last = add(root, "Test", Some(&parent));
    todos::set(root, &first, State::Done).unwrap();
    let mut a = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    let patches = a.todo_patches.len();
    a.hold_picture = true;
    todos::set(root, &last, State::Done).unwrap();
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a]);
    assert!(a.todo_patches.len() > patches);
    press_word(&mut a, "Publish");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.state.window.todo_form().unwrap().id.as_deref(),
        Some(parent.as_str())
    );
}

#[test]
fn state_todo_never_ticks_the_row_that_replaced_the_one_on_screen() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    let first = add(root, "First", None);
    add(root, "Second", None);
    let mut a = StateClient::attach(&mut core, (145, 38));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    a.hold_picture = true;
    todos::remove(root, &first).unwrap();
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a]);
    tick(&mut a, "Second");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("changed"))
    );
    assert_eq!(todos::list(root)[0].state, State::Todo);
}

#[test]
fn state_todo_subscriptions_require_a_matching_peer() {
    let (dir, mut core) = two_files();
    add(dir.path(), "First", None);
    let mut a = StateClient::attach_at(&mut core, (145, 38), TODOS_SINCE - 1);
    settle(&mut core, &mut [&mut a]);
    action(&mut a, SHELL, Action::Todo(Press::Watch(true)));
    settle(&mut core, &mut [&mut a]);
    assert!(a.todo_patches.is_empty());
    assert!(
        a.replies
            .last()
            .is_some_and(|r| r.outcome == Outcome::Rejected)
    );
}

#[test]
fn state_todo_delete_requires_a_visible_answer_and_the_same_children() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    let id = add(root, "Ship", None);
    add(root, "Sign", Some(&id));
    let mut a = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    press_word(&mut a, "Ship");
    settle(&mut core, &mut [&mut a]);
    a.hold_picture = true;
    press_word(&mut a, "Delete");
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("Keep it"), "{}", text_of(&a.grid));
    a.key(Key::Home, false);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(todos::list(root).len(), 2);
    a.hold_picture = false;
    settle(&mut core, &mut [&mut a]);
    // The total is the same, but the actual child changed.
    let old = todos::list(root)[1].id.clone();
    todos::remove(root, &old).unwrap();
    add(root, "Publish", Some(&id));
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(todos::list(root).len(), 2);
    assert!(
        a.state
            .window
            .todo_form()
            .is_some_and(|form| form.error.as_deref().is_some_and(|e| e.contains("changed")))
    );
    press_word(&mut a, "Delete");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Home, false);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(todos::list(root).is_empty());
}

#[test]
fn state_todo_drafts_and_conflict_confirmations_belong_to_one_window() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    add(root, "Release", None);
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut b = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&mut a, &mut b] {
        choose(client, "Show To-dos");
        settle(&mut core, &mut [client]);
        press_word(client, "Release");
        settle(&mut core, &mut [client]);
    }
    a.typed("Draft ");
    b.typed("Ready ");
    b.key(Key::Enter, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(todos::list(root)[0].text, "Ready Release");
    assert!(b.state.window.todo_form().is_none());
    assert_eq!(
        a.state.window.todo_form().unwrap().title.text(),
        "Draft Release"
    );
    a.key(Key::Enter, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.state
            .window
            .todo_form()
            .unwrap()
            .error
            .as_deref()
            .is_some_and(|message| message.contains("Ready Release"))
    );
    assert_eq!(todos::list(root)[0].text, "Ready Release");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(todos::list(root)[0].text, "Ready Release");
    assert!(a.state.window.todo_form().is_none());
}

#[test]
fn state_todo_replaying_a_saved_or_cancelled_dialog_cannot_add_another_task() {
    use cellix_wire::review::todos::{Edit, Priority};
    let (dir, mut core) = two_files();
    let root = dir.path();
    add(root, "Release", None);
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut b = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a, &mut b]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a, &mut b]);
    for save in [false, true] {
        press_word(&mut a, "Add a To-do");
        settle(&mut core, &mut [&mut a, &mut b]);
        let serial = a.state.replica.through;
        let replay = Action::EditTodo(Edit::Save {
            serial,
            title: "Duplicate".into(),
            description: String::new(),
            priority: Priority::None,
            owner: None,
        });
        action(&mut b, SHELL, replay.clone());
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(todos::list(root).len(), 1);
        a.typed("Run checks");
        if save {
            a.key(Key::Enter, true);
        } else {
            a.key(Key::Esc, false);
        }
        settle(&mut core, &mut [&mut a, &mut b]);
        action(&mut a, SHELL, replay);
        settle(&mut core, &mut [&mut a, &mut b]);
        let list = todos::list(root);
        assert_eq!(list.len(), if save { 2 } else { 1 });
        assert!(list.iter().all(|i| i.text != "Duplicate"));
    }
}

#[test]
fn state_todo_picker_opens_a_child_without_a_sidebar_and_stops_watching_after_save() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    let parent = add(root, "Publish", None);
    let id = add(root, "Sign the package", Some(&parent));
    todos::describe(root, &id, "Release notes").unwrap();
    let mut a = StateClient::attach(&mut core, (130, 38));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Open a To-do");
    a.typed("sgn");
    settle(&mut core, &mut [&mut a]);
    let shown = text_of(&a.grid);
    assert!(
        shown.contains("Sign the package") && !shown.contains("Publish"),
        "{shown}"
    );
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.todo_view().is_none());
    assert!(
        text_of(&a.grid).contains("Release notes"),
        "{}",
        text_of(&a.grid)
    );
    let held = a.todo_patches.len();
    add(root, "While editing", None);
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.todo_patches.len(), held);
    a.key(Key::End, false);
    a.typed(" today");
    a.key(Key::Enter, true);
    settle(&mut core, &mut [&mut a]);
    let tasks = todos::list(root);
    let child = tasks.iter().find(|t| t.id == id).unwrap();
    assert_eq!(child.text, "Sign the package today");
    assert_eq!(child.parent.as_deref(), Some(parent.as_str()));
    assert_eq!(child.description, "Release notes");
    let patches = a.todo_patches.len();
    add(root, "Only on demand", None);
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.todo_patches.len(), patches);
}

#[test]
fn state_todo_picker_never_opens_a_replacement_with_the_same_title() {
    let (dir, mut core) = two_files();
    let root = dir.path();
    let original = add(root, "Fix the order", None);
    let mut a = StateClient::attach(&mut core, (130, 38));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Open a To-do");
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("Fix the order"));
    todos::remove(root, &original).unwrap();
    let replacement = add(root, "Fix the order", None);
    core.step_in_window(std::time::Instant::now(), true);
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.todo_form().is_none());
    assert!(
        a.replies
            .iter()
            .rev()
            .take(2)
            .any(|r| r.outcome == Outcome::Rejected)
    );
    choose(&mut a, "Open a To-do");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.state.window.todo_form().unwrap().id.as_deref(),
        Some(replacement.as_str())
    );
}

fn linked_row(root: &std::path::Path, title: &str, file: &str) {
    todos::add_new(
        root,
        todos::New {
            text: title,
            owner: "you",
            source: "you",
            parent: None,
            active: "",
            description: "Hidden description",
            priority: Default::default(),
            comment: Some(todos::CommentLink {
                file: file.into(),
                comment: 47,
            }),
        },
    )
    .unwrap();
}

fn right_click_task(a: &mut StateClient, title: &str) {
    let area = a.state.window.layout().tree.unwrap();
    let y = (0..a.grid.height())
        .find(|y| a.grid.row_text(*y).contains(title))
        .unwrap_or_else(|| panic!("{} missing from {}", title, text_of(&a.grid)));
    a.input(Input::Mouse {
        kind: MouseKind::Right,
        x: f32::from(area.x) + 6.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    });
}

#[test]
fn state_todo_discussion_reveals_its_resolved_card_in_the_requesting_window_only() {
    let (dir, mut core) =
        core_with(&[("other.txt", "alpha\n"), ("notes.txt", "one\ntwo\nthree\n")]);
    let root = dir.path();
    let threads = core.app_mut().threads_for_test();
    for id in 1..=47 {
        threads.push(cellix_review::threads::Thread {
            id,
            file: "notes.txt".into(),
            line: 2,
            quote: "two".into(),
            text: if id == 47 {
                "Discuss shipping".into()
            } else {
                format!("Comment {id}")
            },
            resolved: id == 47,
            ..Default::default()
        });
    }
    linked_row(root, "Ship now", "notes.txt");
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut b = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a, &mut b]);
    let other = b.state.window.active();
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a, &mut b]);
    right_click_task(&mut a, "Ship now");
    press_word(&mut a, "Open Discussion");
    settle(&mut core, &mut [&mut a, &mut b]);
    let text = text_of(&a.grid);
    assert!(text.contains("Discuss shipping"), "{text}");
    assert_eq!(a.state.window.lit_comment(), Some(47));
    assert_ne!(a.state.window.active(), other);
    assert_eq!(b.state.window.active(), other);
    assert_eq!(b.state.window.lit_comment(), None);
    assert!(b.state.window.shown_comments().is_none());
}

#[test]
fn state_todo_discussion_never_opens_a_file_on_a_mismatched_card() {
    let (dir, mut core) =
        core_with(&[("other.txt", "alpha\n"), ("notes.txt", "one\ntwo\nthree\n")]);
    core.app_mut()
        .threads_for_test()
        .push(cellix_review::threads::Thread {
            id: 47,
            file: "other.txt".into(),
            text: "Unrelated".into(),
            ..Default::default()
        });
    linked_row(dir.path(), "Review", "notes.txt");
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut old = StateClient::attach_at(
        &mut core,
        (150, 42),
        cellix_wire::state::TODO_LINKS_SINCE - 1,
    );
    settle(&mut core, &mut [&mut a, &mut old]);
    let before = a.state.window.active();
    for window in [&mut a, &mut old] {
        choose(window, "Show To-dos");
    }
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(
        old.state.window.todo_view().unwrap().items[0]
            .comment
            .is_none()
    );
    right_click_task(&mut a, "Review");
    press_word(&mut a, "Open Discussion");
    settle(&mut core, &mut [&mut a, &mut old]);
    assert_eq!(a.state.window.active(), before);
    assert_eq!(a.state.window.lit_comment(), None);
    assert!(
        a.state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("no longer available"))
    );
}

#[test]
fn state_todo_compact_discussion_never_paints_a_hidden_tabs_close_on_the_task_count() {
    let (dir, mut core) = core_with(&[("notes.txt", "one")]);
    core.app_mut()
        .threads_for_test()
        .push(cellix_review::threads::Thread {
            id: 47,
            file: "notes.txt".into(),
            quote: "one".into(),
            line: 1,
            text: "Discussion".into(),
            ..Default::default()
        });
    linked_row(dir.path(), "Publish", "notes.txt");
    let mut a = StateClient::attach(&mut core, (58, 34));
    settle(&mut core, &mut [&mut a]);
    // With room to stand under the file, the discussion takes the drawer's place.
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    right_click_task(&mut a, "Publish");
    press_word(&mut a, "Open Discussion");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.lit_comment(), Some(47));
    assert!(a.state.window.layout().tree.is_none());
    let side = a.state.window.layout().side.unwrap();
    assert!(side.under && a.grid.text().contains("Discussion"));
    // In a window too short for that it covers it.
    a.state.window.side.put_away();
    let out = a.state.resize((58, 16));
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    let area = a.state.window.layout().tree.unwrap();
    let header = |c: &StateClient| {
        c.grid
            .row_text(0)
            .chars()
            .take(area.w.into())
            .collect::<String>()
    };
    let title = header(&a);
    assert!(title.contains("0 of 1"), "{title}");
    a.state.window.side.bring();
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert_eq!(a.state.window.layout().tabs.w, 0);
    assert_eq!(header(&a), title);
    let measure = cellix_render::FontMeasure::new(19, 56).with_type_row(40);
    a.state.window.draw(&a.state.replica, &mut a.grid, &measure);
    assert_eq!(
        header(&a),
        title,
        "the zero-width editor must not paint into the sidebar"
    );
}

#[test]
fn state_todo_give_never_saves_a_draft_for_an_unoffered_recipient() {
    use cellix_wire::review::todos::{Fields, Give, GiveFrom};
    let (dir, mut core) = two_files();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > agent-input.txt");
    let mut a = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    press_word(&mut a, "Add a To-do");
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.todo_form().is_some());
    let serial = a.state.replica.through;
    let mut recipient = core
        .app()
        .state_givers()
        .groups
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .find(|g| matches!(g.to, cellix_wire::compass::GiveTo::Tab(_)))
        .unwrap();
    recipient.label = "Renamed".into();
    let from = GiveFrom::Dialog {
        serial,
        fields: Fields {
            title: "Should not be saved".into(),
            description: String::new(),
            priority: Default::default(),
            owner: None,
        },
    };
    let give = Give {
        from,
        recipient,
        default: false,
    };
    action(&mut a, SHELL, Action::GiveTodo(Box::new(give)));
    settle(&mut core, &mut [&mut a]);
    assert!(a.replies.last().is_some_and(|r| {
        r.outcome == Outcome::Rejected
            && r.correction
                .as_deref()
                .is_some_and(|s| s.contains("available agents changed"))
    }));
    assert!(todos::list(dir.path()).is_empty());
    assert!(
        std::fs::read(dir.path().join("agent-input.txt"))
            .unwrap_or_default()
            .is_empty()
    );
    a.typed("Still editable");
    a.key(Key::Enter, true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(todos::list(dir.path())[0].text, "Still editable");
}

#[test]
fn state_todo_give_never_sends_a_rewritten_description_from_the_row_or_dialog() {
    use cellix_wire::review::todos::{Fields, Give, GiveFrom};
    let (dir, mut core) = two_files();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > agent-input.txt");
    let id = add(dir.path(), "Publish", None);
    todos::describe(dir.path(), &id, "Review the draft").unwrap();
    let mut a = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a]);
    choose(&mut a, "Show To-dos");
    settle(&mut core, &mut [&mut a]);
    let row = &a.todo_patches.last().unwrap().rows[0];
    let from = GiveFrom::Row {
        id: id.clone(),
        version: row.version,
    };
    let recipient = core
        .app()
        .state_givers()
        .groups
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .find(|g| matches!(g.to, cellix_wire::compass::GiveTo::Tab(_)))
        .unwrap();
    let request = |from| {
        Action::GiveTodo(Box::new(Give {
            from,
            recipient: recipient.clone(),
            default: false,
        }))
    };
    todos::describe(dir.path(), &id, "Other work").unwrap();
    action(&mut a, SHELL, request(from));
    settle(&mut core, &mut [&mut a]);
    assert!(a.replies.last().is_some_and(|r| {
        r.outcome == Outcome::Rejected
            && r.correction
                .as_deref()
                .is_some_and(|s| s.contains("task changed"))
    }));
    press_word(&mut a, "Publish");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.state.window.todo_form().unwrap().description.text(),
        "Other work"
    );
    let serial = a.state.replica.through;
    todos::describe(dir.path(), &id, "Replaced again").unwrap();
    let from = GiveFrom::Dialog {
        serial,
        fields: Fields {
            title: "Revised title".into(),
            description: "Other work".into(),
            priority: Default::default(),
            owner: None,
        },
    };
    action(&mut a, SHELL, request(from));
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.replies
            .last()
            .is_some_and(|r| r.outcome == Outcome::Rejected
                && r.correction
                    .as_deref()
                    .is_some_and(|s| s.contains("to-do changed"))),
        "{:?}",
        a.replies
    );
    let list = todos::list(dir.path());
    assert_eq!(list[0].text, "Publish");
    assert_eq!(list[0].state, State::Todo);
    assert_eq!(list[0].description, "Replaced again");
    assert!(
        std::fs::read(dir.path().join("agent-input.txt"))
            .unwrap_or_default()
            .is_empty()
    );
}
