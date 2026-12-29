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
