//! What needs the person is counted once, from one list, and every place that says how many
//! reads it: the status bar's "An agent needs you", the bell, the Notifications tab, the
//! workspace's tile and the Agents icon's alert (to-do 65). The bell said 2 beside a bar that
//! said 1, and Notifications 3, each having worked its own count out.

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::{Event, Key, KeyEvent};
use cellix_render::Grid;

use super::{App, TileState};

fn news(session: &str, agent: &str, state: AgentState, detail: &str) -> AgentEvent {
    AgentEvent {
        session: session.into(),
        agent: agent.into(),
        state,
        detail: detail.into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// The bell's number, read off the status bar where it's drawn.
fn bell_says(app: &App) -> String {
    let grid = screen(app);
    let (at, end) = app.status_bell().expect("a bell");
    let row: Vec<char> = grid.row_text(app.size().1 - 1).chars().collect();
    let said: String = row[usize::from(at)..usize::from(end).min(row.len())]
        .iter()
        .filter(|c| c.is_ascii_digit())
        .collect();
    said
}

/// News that reaches the agents and their tabs' marks but not the inbox, as news did when one
/// count was made from the agents and another from the inbox.
fn heard_only(app: &mut App, tab: usize, event: AgentEvent) {
    app.dock.sessions[tab].doing = match event.state {
        AgentState::Working => crate::dock::Doing::Working,
        AgentState::NeedsYou => crate::dock::Doing::NeedsYou,
        _ => crate::dock::Doing::Idle,
    };
    app.agents.update(event);
}

fn bar(app: &App) -> String {
    screen(app).row_text(app.size().1 - 1)
}

#[test]
#[cfg(unix)]
fn needs_you_counts_agree_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let first = app.tab_for("Claude Code", "s1");
    let second = app.tab_for("Codex", "s2");
    // One agent asks, and another finished its turn: one thing needs the person, and one is
    // news.
    app.serve(Request::Agent(news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Claude Code asks to run cargo publish",
    )));
    app.serve(Request::Agent(news(
        "s2",
        "Codex",
        AgentState::Idle,
        "Finished",
    )));
    app.poll();
    let listed = app.inbox_listed();
    assert_eq!(app.needing_you(), 1);
    assert_eq!(
        crate::inbox::count(&listed),
        1,
        "the bell's and the tab's: {listed:?}"
    );
    assert_eq!(bell_says(&app), "1", "{}", bar(&app));
    assert!(
        bar(&app).contains("An agent needs you (1)"),
        "{}",
        bar(&app)
    );
    assert_eq!(app.tile_state(), TileState::NeedsYou);

    // The agent goes on without a word Cellix heard as an answer, as when its news only reached
    // the list: on the next poll every count lets go together, and the bell counts the news.
    heard_only(
        &mut app,
        first,
        news("s1", "Claude Code", AgentState::Working, "Working"),
    );
    app.poll();
    assert_eq!(app.needing_you(), 0);
    assert!(!app.inbox.has("ask:s1"), "{:?}", app.inbox.items);
    assert_eq!(bell_says(&app), "1", "the finished turn: {}", bar(&app));
    assert!(!bar(&app).contains("needs you"), "{}", bar(&app));
    assert_ne!(app.tile_state(), TileState::NeedsYou);

    // And news of an ask the inbox hasn't had is counted at once, and noted on the next poll,
    // where it's the bell's too.
    heard_only(
        &mut app,
        second,
        news(
            "s2",
            "Codex",
            AgentState::NeedsYou,
            "Codex asks to run rm -rf target",
        ),
    );
    assert_eq!(app.needing_you(), 1, "counted before it's noted");
    app.poll();
    assert!(app.inbox.has("ask:s2"));
    assert_eq!(app.needing_you(), 1, "not twice once it's noted");
    assert_eq!(bell_says(&app), "1");
    let title = &app
        .inbox
        .items
        .iter()
        .find(|w| w.key == "ask:s2")
        .unwrap()
        .title;
    assert_eq!(title, "Codex asks to run rm -rf target");

    // Let go of with its ×, it stays out while that ask lasts, and the counts go with it.
    app.inbox.dismiss("ask:s2");
    app.poll();
    assert!(!app.inbox.has("ask:s2"), "not brought back");
    assert_eq!(app.needing_you(), 0);
    // A new ask after it went on is news again.
    heard_only(
        &mut app,
        second,
        news("s2", "Codex", AgentState::Working, "Working"),
    );
    app.poll();
    heard_only(
        &mut app,
        second,
        news("s2", "Codex", AgentState::NeedsYou, "Codex asks again"),
    );
    app.poll();
    assert!(app.inbox.has("ask:s2"));
    assert_eq!(app.needing_you(), 1);
}

/// A reattached tab can show its waiting mark before the agent's hook
/// supplies the details. That is still just one question.
#[test]
#[cfg(unix)]
fn the_agents_question_replaces_the_waiting_mark_from_its_rejoined_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let tab = app.tab_for("Claude Code", "s1");
    app.dock.sessions[tab].doing = crate::dock::Doing::NeedsYou;
    app.poll();
    assert_eq!(bell_says(&app), "1");
    let key = format!("ask:tab:{}", app.dock.sessions[tab].tab_key());
    assert!(app.inbox.has(&key));
    assert_eq!(app.inbox.take_fresh().len(), 1);
    app.serve(Request::Agent(news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Claude Code asks to run cargo publish",
    )));
    app.poll();
    assert_eq!(bell_says(&app), "1", "{:?}", app.inbox.items);
    assert!(!app.inbox.has(&key));
    assert!(app.inbox.has("ask:s1"));
    assert!(
        app.inbox.take_fresh().is_empty(),
        "the details replace the generic ask silently"
    );
}

#[test]
#[cfg(unix)]
fn a_dead_agent_does_not_send_a_second_notification_from_its_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let tab = app.tab_for("Claude Code", "s1");
    let event = news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Run the command?",
    );
    app.serve(Request::Agent(event.clone()));
    app.poll();
    assert_eq!(bell_says(&app), "1");
    assert_eq!(app.inbox.take_fresh().len(), 1);
    app.serve(Request::Agent(event));
    app.poll();
    assert!(
        app.inbox.take_fresh().is_empty(),
        "a repeated hook describes the same question"
    );
    app.agents
        .running
        .iter_mut()
        .find(|a| a.session == "s1")
        .unwrap()
        .pid = Some(u32::MAX);
    app.tick();
    app.poll();
    assert!(
        app.inbox.take_fresh().is_empty(),
        "a stale mark must not revive the question"
    );
    assert_eq!(app.needing_you(), 0);
    assert!(!app.dock.sessions[tab].exited);
}

/// Every kind of thing the inbox holds, by what the person can do about it: "An agent needs
/// you" is said only where one stands still until they act, and the bar, the bell, the tile,
/// Notifications' own filter and the line Desktop's row says, seen or not, go by that one rule
/// (`Want::needs_you`). The bar had counted answers to comments and files two agents write,
/// which Desktop's row and bell let go of (the person, 24 December 2026, #287).
#[test]
fn every_kind_needs_the_person_everywhere_or_nowhere() {
    use crate::inbox::{Kind, Target, Waiting};
    for (kind, stands_still) in [
        (Kind::Permission, true),
        (Kind::Question, true),
        (Kind::Plan, true),
        // Read when they like: the agent went on.
        (Kind::Reply, false),
        (Kind::Finished, false),
        (Kind::TestFailed, false),
        (Kind::Context, false),
        // One could be given another port; neither waits to be told.
        (Kind::Clash, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.inbox.note(Waiting {
            kind,
            key: "one".into(),
            title: "Something happened".into(),
            detail: String::new(),
            since: std::time::Instant::now(),
            target: Target::Session("Codex".into()),
            occurrence: 0,
        });
        let needing = usize::from(stands_still);
        assert_eq!(app.needing_you(), needing, "{kind:?}");
        assert_eq!(
            bar(&app).contains("An agent needs you (1)"),
            stands_still,
            "{kind:?}: {}",
            bar(&app)
        );
        assert_eq!(
            app.tile_state() == TileState::NeedsYou,
            stands_still,
            "{kind:?}"
        );
        // The bell counts it either way, amber only where it needs the person.
        assert_eq!(bell_says(&app), "1", "{kind:?}");
        let listed = app.inbox_listed();
        let amber = crate::inbox::bell_colour(&listed, app.theme()) == Some(app.theme().attention);
        assert_eq!(amber, stands_still, "{kind:?}");
        // Desktop reads the kind off the summary, and says it in a line that stays while the
        // thing stands, seen or not, only where it needs the person.
        let sent = format!("{:?}", app.summary().inbox[0].kind);
        let line = |seen| {
            cellix_components::want::line(&[cellix_components::want::Waiting {
                kind: &sent,
                key: None,
                title: "Something happened",
                who: None,
                age: 5,
                current: true,
                seen,
            }])
        };
        assert!(line(false).is_some(), "{kind:?}");
        assert_eq!(
            line(true).is_some(),
            stands_still || kind == Kind::TestFailed,
            "{kind:?}"
        );
        assert_eq!(
            cellix_components::want::Want::of_kind(&sent).needs_you(),
            stands_still,
            "{kind:?}"
        );
    }
}

/// An answer to a comment is news until it's read, wherever it's read: its card's end in view
/// in Comments while the window is the one in front, wherever it was opened from.
#[test]
fn an_answer_to_a_comment_is_news_until_its_read_anywhere() {
    use crate::threads::Hit;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&dir.path().join("note.md")).unwrap();
    app.threads.push(cellix_review::threads::Thread {
        id: 1,
        file: "note.md".into(),
        line: 1,
        quote: "The cache goes first.".into(),
        text: "Why first?".into(),
        ..Default::default()
    });
    let answered = |app: &mut App| {
        let (found, _known) = std::sync::mpsc::channel();
        app.serve(Request::Reply {
            id: 1,
            author: "Codex".into(),
            text: "It saves a read.".into(),
            found,
        });
        assert!(app.inbox.has("reply:1"));
        assert_eq!(app.needing_you(), 0);
    };
    let looked = |app: &mut App| {
        screen(app);
        app.poll();
        screen(app);
        app.poll();
    };
    // Comments isn't showing: it waits to be read.
    app.dock.open = false;
    answered(&mut app);
    looked(&mut app);
    assert!(app.inbox.has("reply:1"), "not read yet");
    // Shown in a window behind another, nobody has read it.
    app.set_window_focused(false);
    app.dock.open = true;
    app.dock.show_comments();
    looked(&mut app);
    assert!(app.inbox.has("reply:1"), "the window is behind another");
    app.set_window_focused(true);
    looked(&mut app);
    assert!(!app.inbox.has("reply:1"), "read in Comments");
    // Its card opened, with Comments since put away: only its words read it.
    app.dock.open = false;
    answered(&mut app);
    app.thread_hit(Hit::Open(1));
    app.poll();
    assert!(app.inbox.has("reply:1"), "opened, its words not shown yet");
    app.dock.open = true;
    app.dock.show_comments();
    looked(&mut app);
    assert!(!app.inbox.has("reply:1"), "and shown");
    // Out of view under others, it stays until it's scrolled to.
    for id in 2..30 {
        app.threads.push(cellix_review::threads::Thread {
            id,
            file: "note.md".into(),
            line: 1,
            quote: "The cache goes first.".into(),
            text: "Another".into(),
            ..Default::default()
        });
    }
    app.dock.open = true;
    app.dock.show_comments();
    let last = 100_000;
    app.dock.tops.set(super::Front::Comments, last);
    answered(&mut app);
    let at_the_end = screen(&app).text().contains("It saves a read.");
    looked(&mut app);
    assert_eq!(app.inbox.has("reply:1"), !at_the_end);
    let other_end = if at_the_end { last } else { 0 };
    answered(&mut app);
    app.dock.tops.set(super::Front::Comments, other_end);
    looked(&mut app);
    assert_eq!(
        app.inbox.has("reply:1"),
        !screen(&app).text().contains("It saves a read.")
    );
}

/// An answer is read once its own last words have stood on the screen, wide or stacked: not by
/// its card's frame, a short card's buttons, or the buttons left at the top of a card scrolled
/// away (codex-review, #287).
#[test]
fn an_answer_is_read_only_once_its_last_words_are_on_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
    for (size, short) in [((150, 40), false), ((64, 40), true)] {
        let mut app = App::new(dir.path().to_path_buf(), size);
        app.open(&dir.path().join("note.md")).unwrap();
        for id in 1..12 {
            app.threads.push(cellix_review::threads::Thread {
                id,
                file: "note.md".into(),
                line: 1,
                quote: "The cache goes first.".into(),
                text: "Why first?".into(),
                ..Default::default()
            });
        }
        let last = "Ends just here.";
        let (mut read, mut waits) = (0, 0);
        for top in 0..60 {
            let (found, _known) = std::sync::mpsc::channel();
            app.serve(Request::Reply {
                id: 3,
                author: "Codex".into(),
                text: format!("It saves a read.\n\nThen more.\n\n{last}"),
                found,
            });
            // One answer on the card, so its last words are this one's.
            let thread = app.threads.iter_mut().find(|t| t.id == 3).unwrap();
            thread.replies.drain(..thread.replies.len() - 1);
            app.lit_thread = None;
            app.dock.open = true;
            app.dock.show_comments();
            app.dock.tops.set(super::Front::Comments, top);
            let shown = screen(&app).text().contains(last);
            app.poll();
            assert_eq!(app.inbox.has("reply:3"), !shown, "{size:?} from {top}");
            if shown {
                read += 1;
            } else {
                waits += 1;
            }
        }
        assert!(waits > 0, "{size:?}");
        assert_eq!(
            read == 0,
            short,
            "{size:?}: a short card has no answer on it"
        );
    }
}

/// What's read is the answer that was shown: one that comes on the same comment before the next
/// poll, with Comments since put away, waits to be read (codex-review, #287).
#[test]
fn an_answer_come_since_the_one_shown_waits_to_be_read() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&dir.path().join("note.md")).unwrap();
    app.threads.push(cellix_review::threads::Thread {
        id: 1,
        file: "note.md".into(),
        line: 1,
        quote: "The cache goes first.".into(),
        text: "Why first?".into(),
        ..Default::default()
    });
    let answered = |app: &mut App, words: &str| {
        let (found, _known) = std::sync::mpsc::channel();
        app.serve(Request::Reply {
            id: 1,
            author: "Codex".into(),
            text: words.into(),
            found,
        });
    };
    app.dock.open = true;
    app.dock.show_comments();
    answered(&mut app, "It saves a read.");
    assert!(screen(&app).text().contains("It saves a read."));
    // The server hears what came before it polls the app.
    app.dock.open = false;
    answered(&mut app, "And it halves the wait.");
    assert!(!screen(&app).text().contains("And it halves the wait."));
    app.poll();
    assert!(app.inbox.has("reply:1"), "the second wasn't shown");
    assert_eq!(bell_says(&app), "1");
    app.dock.open = true;
    assert!(screen(&app).text().contains("And it halves the wait."));
    app.poll();
    assert!(!app.inbox.has("reply:1"), "read");
}

/// Letting go of a question lets go of that one. Codex's next, which its hook says with no word
/// between that the first was answered, is on the bar, the bell and the list; the same one said
/// again while it stands stays out; and asked again once it's over, it's new. The hooks' own
/// messages, in Codex's order: PermissionRequest, then PostToolUse only where it ran
/// (codex-review, #287; the terminal's × had hidden the next question since before 0.41.1).
#[test]
#[cfg(unix)]
fn letting_go_of_a_question_leaves_the_next_one_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut app = App::new(root.clone(), (150, 40));
    app.tab_for("Codex", "cx-1");
    let server = cellix_agent::start(&root, std::sync::Arc::default()).unwrap();
    let hook = |app: &mut App, kind: &'static str, command: &str, state: AgentState| {
        let input = serde_json::json!({"cwd": root, "session_id": "cx-1", "tool_name": "Bash",
            "tool_input": {"command": command}});
        let said = std::thread::spawn(move || {
            cellix_agent::hook::handle_for("Codex", kind, &input.to_string())
        });
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut heard = false;
        while !(heard && said.is_finished()) {
            assert!(std::time::Instant::now() < end, "{kind} {command}");
            let wait = std::time::Duration::from_millis(20);
            if let Ok(request) = server.requests.recv_timeout(wait) {
                heard |= matches!(&request, Request::Agent(event) if event.state == state);
                app.serve(request);
            }
        }
    };
    let asks = |app: &mut App, command: &str| hook(app, "notify", command, AgentState::NeedsYou);
    let shown = |app: &App| -> Vec<String> {
        let asked = app.inbox.items.iter().filter(|w| w.key == "ask:cx-1");
        asked.map(|w| w.title.clone()).collect()
    };
    let agree = |app: &mut App, title: Option<&str>| {
        // Before the poll that makes the list square with the agents, and after it.
        for _ in 0..2 {
            assert_eq!(shown(app), title.into_iter().collect::<Vec<_>>());
            let count = usize::from(title.is_some());
            assert_eq!(app.needing_you(), count, "{title:?}");
            assert_eq!(bar(app).contains("An agent needs you (1)"), count == 1);
            app.poll();
        }
    };
    let let_go = |app: &mut App| {
        let item = app
            .inbox
            .items
            .iter()
            .find(|w| w.key == "ask:cx-1")
            .unwrap();
        let occurrence = item.occurrence;
        assert!(app.inbox.dismiss_shown("ask:cx-1", occurrence));
    };
    let (publish, remove) = (
        "Codex asks to run cargo publish",
        "Codex asks to run rm -r target",
    );
    asks(&mut app, "cargo publish");
    agree(&mut app, Some(publish));
    let_go(&mut app);
    agree(&mut app, None);
    // The same question said again is the one let go of.
    asks(&mut app, "cargo publish");
    agree(&mut app, None);
    // Denied it, Codex asks for something else at once.
    asks(&mut app, "rm -r target");
    agree(&mut app, Some(remove));
    // The first is over by then: asked once more, it's new.
    let_go(&mut app);
    asks(&mut app, "cargo publish");
    agree(&mut app, Some(publish));
    // Over and asked again between two polls.
    let_go(&mut app);
    hook(&mut app, "tool-done", "cargo publish", AgentState::Working);
    asks(&mut app, "cargo publish");
    agree(&mut app, Some(publish));
}

/// Two helpers of one agent ask: the one let go of still stands when the other is answered, and
/// stays out; the other, while it stood, was shown.
#[test]
#[cfg(unix)]
fn a_question_let_go_of_stays_out_while_its_helper_asks_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.tab_for("Claude Code", "s1");
    let says = |app: &mut App, by: &str, state: AgentState, words: &str| {
        let mut event = news("s1", "Claude Code", state, words);
        event.by = Some(by.into());
        app.serve(Request::Agent(event));
    };
    says(
        &mut app,
        "a1",
        AgentState::NeedsYou,
        "Claude Code asks to run make",
    );
    app.poll();
    app.inbox.dismiss("ask:s1");
    says(
        &mut app,
        "a2",
        AgentState::NeedsYou,
        "Claude Code asks to run rm -r build",
    );
    assert_eq!(app.needing_you(), 1, "the other helper's");
    app.poll();
    assert_eq!(app.needing_you(), 1);
    says(&mut app, "a2", AgentState::Working, "Working");
    assert_eq!(app.needing_you(), 0, "{:?}", app.inbox.items);
    app.poll();
    assert_eq!(app.needing_you(), 0, "{:?}", app.inbox.items);
}

/// What's let go of is one helper's question. It's over the moment that helper goes on, though
/// another one's still stands, so asked anew it shows; and two helpers asking the same words
/// are two questions (codex-review, #287).
#[test]
fn each_helpers_question_is_let_go_of_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.tab_for("Claude Code", "s1");
        app
    };
    let says = |app: &mut App, by: &str, state: AgentState, words: &str| {
        let mut event = news("s1", "Claude Code", state, words);
        event.by = Some(by.into());
        app.serve(Request::Agent(event));
    };
    let (make, remove) = (
        "Claude Code asks to run make",
        "Claude Code asks to run rm -r build",
    );
    let agree = |app: &mut App, title: Option<&str>| {
        for _ in 0..2 {
            assert_eq!(app.needing_you(), usize::from(title.is_some()), "{title:?}");
            app.poll();
            let asked = app.inbox.items.iter().filter(|w| w.key == "ask:s1");
            let shown: Vec<_> = asked.map(|w| w.title.as_str()).collect();
            assert_eq!(shown, title.into_iter().collect::<Vec<_>>());
        }
    };
    let mut app = start();
    says(&mut app, "a1", AgentState::NeedsYou, make);
    agree(&mut app, Some(make));
    app.inbox.dismiss("ask:s1");
    says(&mut app, "a2", AgentState::NeedsYou, remove);
    agree(&mut app, Some(remove));
    app.inbox.dismiss("ask:s1");
    agree(&mut app, None);
    // The first goes on while the second still asks, and asks the same anew.
    says(&mut app, "a1", AgentState::Working, "Working");
    agree(&mut app, None);
    says(&mut app, "a1", AgentState::NeedsYou, make);
    agree(&mut app, Some(make));

    // The same words from another while a Dismiss of the first's is on its way: it lands on
    // nothing, and the other's stays as the first goes on, before a poll and after.
    let shown = |app: &App| {
        let row = app.inbox.items.iter().find(|w| w.key == "ask:s1");
        row.unwrap().occurrence
    };
    let mut app = start();
    says(&mut app, "a1", AgentState::NeedsYou, make);
    let first = shown(&app);
    says(&mut app, "a1", AgentState::NeedsYou, make);
    assert_eq!(shown(&app), first, "said again by the same one");
    says(&mut app, "a2", AgentState::NeedsYou, make);
    let second = shown(&app);
    assert_ne!(second, first);
    assert!(!app.inbox.dismiss_shown("ask:s1", first));
    says(&mut app, "a1", AgentState::Working, "Working");
    assert_eq!(shown(&app), second);
    agree(&mut app, Some(make));

    // The same words from two: letting go of one leaves the other, and then that one too.
    let mut app = start();
    says(&mut app, "a1", AgentState::NeedsYou, make);
    says(&mut app, "a2", AgentState::NeedsYou, make);
    agree(&mut app, Some(make));
    app.inbox.dismiss("ask:s1");
    agree(&mut app, Some(make));
    app.inbox.dismiss("ask:s1");
    agree(&mut app, None);
    says(&mut app, "a2", AgentState::Working, "Working");
    agree(&mut app, None);
    says(&mut app, "a2", AgentState::NeedsYou, make);
    agree(&mut app, Some(make));
}

/// A comment on `file`, with others before it, so its card is far down the list.
fn commented(app: &mut App, file: &str, id: u32) {
    for n in 1..=id {
        app.threads.push(cellix_review::threads::Thread {
            id: n,
            file: file.into(),
            line: 1,
            quote: "The cache goes first.".into(),
            text: "Why first?".into(),
            ..Default::default()
        });
    }
}

fn answer(app: &mut App, id: u32, words: &str) {
    let (found, _known) = std::sync::mpsc::channel();
    app.serve(Request::Reply {
        id,
        author: "Codex".into(),
        text: words.into(),
        found,
    });
}

/// Find in Comments draws the list into grids nobody sees, to look for where a match shows:
/// an answer that was only in one of those waits to be read (codex-review, #287).
#[test]
fn an_answer_find_only_looked_past_waits_to_be_read() {
    use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&dir.path().join("note.md")).unwrap();
    commented(&mut app, "note.md", 14);
    app.dock.open = true;
    app.dock.show_comments();
    app.dock.focused = true;
    app.dock.tops.set(super::Front::Comments, 0);
    answer(&mut app, 14, "It saves a needle.");
    assert!(!screen(&app).text().contains("It saves a needle."));
    app.poll();
    // A press on the pane, where nothing takes it, and Find is the list's.
    let panel = app.dock_panel().unwrap();
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x: panel.x + 3,
            y: panel.y,
            fine_x: f32::from(panel.x + 3),
            fine_y: f32::from(panel.y) + 0.5,
            mods: Mods::default(),
        }));
    }
    app.handle(Event::Key(KeyEvent::ctrl('f')));
    for letter in "needle".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(letter))));
    }
    assert!(
        screen(&app).text().contains("It saves a needle."),
        "Find went to it"
    );
    // Put away in the same go, the list back at its top, before the window drew it again.
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
    app.dock.tops.set(super::Front::Comments, 0);
    app.poll();
    assert!(
        app.inbox.has("reply:14"),
        "never shown without Find over it"
    );
}

/// An answer is read by a frame the window has shown, not by one that was only drawn: a window
/// that never says it showed it, that showed only a later one without it, or that went behind
/// before it did, has read nothing (codex-review, #287).
#[test]
fn an_answer_is_read_once_the_window_has_shown_it_not_as_its_drawn() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&dir.path().join("note.md")).unwrap();
    commented(&mut app, "note.md", 14);
    app.dock.open = true;
    app.dock.show_comments();
    // A server's window: it says itself which draw it has shown.
    app.client_windows = true;
    app.lit_thread = Some(14);
    let drawn = |app: &mut App, there: bool| {
        app.dock.tops.set(super::Front::Comments, 0);
        if there {
            app.show_lit_comment(14);
        }
        assert_eq!(screen(app).text().contains("It saves a read."), there);
        app.view.draws.borrow().number()
    };
    let waits = |app: &mut App| {
        app.poll();
        app.inbox.has("reply:14")
    };
    let view = app.views.current;
    answer(&mut app, 14, "It saves a read.");
    drawn(&mut app, true);
    assert!(waits(&mut app), "drawn, and never shown");
    let without = drawn(&mut app, false);
    app.draw_shown(view, without);
    assert!(waits(&mut app), "only the next one was shown, without it");
    let behind = drawn(&mut app, true);
    app.view.in_front = false;
    app.draw_shown(view, behind);
    assert!(waits(&mut app), "the window went behind first");
    app.view.in_front = true;
    // The one shown has the first answer; another came as it was on its way.
    let first = drawn(&mut app, true);
    answer(&mut app, 14, "It saves a read. And it halves the wait.");
    app.draw_shown(view, first);
    assert!(waits(&mut app), "the newer one");
    let second = drawn(&mut app, true);
    app.draw_shown(view, second);
    assert!(!waits(&mut app), "shown");
}

/// Another set of comments taken in has no news of the one before: not of an answer that waited,
/// nor by a frame of the old set shown only now, nor by a reply begun on it, though the
/// comment's number is the same (#287).
#[test]
fn another_set_of_comments_leaves_no_news_of_the_one_before() {
    let (_dir, mut app) = with_comments((150, 40));
    app.client_windows = true;
    let view = app.views.current;
    answer(&mut app, MID, "It saves a read.");
    app.lit_thread = Some(MID);
    app.show_lit_comment(MID);
    assert!(row_with(&app, &screen(&app), "It saves a read.").is_some());
    let old = app.view.draws.borrow().number();
    app.thread_hit(crate::threads::Hit::Reply(MID));
    assert!(app.answering.is_some());
    // As they're read from the file: the same comments, and none of the same replies.
    let text = serde_json::to_string(&app.threads).unwrap();
    let file = app.threads_file.borrow().clone();
    app.take_threads(serde_json::from_str(&text).unwrap(), file);
    assert!(!app.inbox.has(NEWS), "of the set before");
    assert!(app.reply_news.is_empty() && app.answering.is_none());
    answer(&mut app, MID, "And it halves the wait.");
    app.draw_shown(view, old);
    app.poll();
    assert!(app.inbox.has(NEWS), "read by a frame of the old set");
}

/// The comment the answers are to: enough others stand before it and after it that its card
/// comes to the pane's foot and goes out over its top.
const MID: u32 = 12;
const NEWS: &str = "reply:12";
/// How far those comments are scrolled through.
fn tops() -> std::ops::Range<usize> {
    0..150
}

/// Twice as many comments on a page, in Comments.
fn with_comments(size: (u16, u16)) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), size);
    app.open(&dir.path().join("note.md")).unwrap();
    commented(&mut app, "note.md", MID * 2);
    app.dock.open = true;
    app.dock.show_comments();
    (dir, app)
}

fn at_top(app: &mut App, top: usize) {
    app.lit_thread = None;
    app.dock.tops.set(super::Front::Comments, top);
}

/// The rows of Comments, each with its place. Not the screen's: the tree beside it lists a file
/// by its name once it has seen it, and the bar says for a while who answered.
fn rows_in_pane(app: &App, grid: &Grid) -> Vec<(u16, String)> {
    let Some(panel) = app.dock_panel() else {
        return Vec::new();
    };
    (panel.y..panel.bottom())
        .map(|y| {
            let cells = &grid.row(y)[usize::from(panel.x)..usize::from(panel.right())];
            (y, cells.iter().map(|cell| cell.symbol.as_str()).collect())
        })
        .collect()
}

/// The row of Comments that has `words`.
fn row_with(app: &App, grid: &Grid, words: &str) -> Option<u16> {
    let mut rows = rows_in_pane(app, grid).into_iter();
    rows.find(|(_, row)| row.contains(words)).map(|(y, _)| y)
}

/// Whether `words` are painted in Comments, from a place on it: a pill's are, whole, over cells
/// cut at its width.
fn painted_with(app: &App, grid: &Grid, words: &str) -> bool {
    let Some(panel) = app.dock_panel() else {
        return false;
    };
    let unit = cellix_render::UNIT;
    grid.paint.iter().any(|paint| match paint {
        cellix_render::Paint::Text { x, y, text, .. } => {
            let across = i32::from(panel.x) * unit..i32::from(panel.right()) * unit;
            let down = i32::from(panel.y) * unit..i32::from(panel.bottom()) * unit;
            across.contains(x) && down.contains(y) && text.contains(words)
        }
        _ => false,
    })
}

/// An answer's last words are words: with blank rows after them, it's read with the words on
/// the pane's last row, and not with only the blank rows in view (codex-review, #287).
#[test]
fn an_answer_that_ends_in_blank_rows_is_read_by_its_words() {
    let (_dir, mut app) = with_comments((150, 40));
    let panel = app.dock_panel().unwrap();
    let last = "Do not ship.";
    let (mut at_foot, mut gone_above) = (false, false);
    let mut before = None;
    for top in tops() {
        app.threads[MID as usize - 1].replies.clear();
        answer(&mut app, MID, &format!("{last}\n\n"));
        at_top(&mut app, top);
        let row = row_with(&app, &screen(&app), last);
        app.poll();
        assert_eq!(app.inbox.has(NEWS), row.is_none(), "from {top}");
        at_foot |= row == Some(panel.bottom() - 1);
        // One row on from the words at the top, the pane starts with the row after them.
        gone_above |= before == Some(panel.y) && row.is_none();
        before = row;
    }
    assert!(at_foot, "the words on the last row");
    assert!(gone_above, "only what's after them");
}

/// What's drawn over an answer's last words, as a language server's card over the pane, keeps it
/// waiting; the same card over other rows doesn't.
#[test]
fn an_answer_under_a_card_waits_to_be_read() {
    let (_dir, mut app) = with_comments((150, 40));
    let last = "It saves a read.";
    answer(&mut app, MID, last);
    app.client_windows = true;
    let top = tops()
        .find(|top| {
            at_top(&mut app, *top);
            row_with(&app, &screen(&app), last).is_some_and(|y| (12..30).contains(&y))
        })
        .expect("the words mid-pane");
    at_top(&mut app, top);
    let row = row_with(&app, &screen(&app), last).unwrap();
    let x = app.dock_panel().unwrap().x;
    app.client_windows = false;
    // The card stands two rows under the place it's about.
    app.view.hover_info = Some(("fn cache()".repeat(5), (x, row - 2)));
    assert!(row_with(&app, &screen(&app), last).is_none(), "covered");
    app.poll();
    assert!(app.inbox.has(NEWS));
    app.view.hover_info = Some(("fn cache()".repeat(5), (x, row - 8)));
    assert_eq!(row_with(&app, &screen(&app), last), Some(row));
    app.poll();
    assert!(!app.inbox.has(NEWS));
}

/// What counts is the list that was drawn, not one laid out again after it: the notice of what
/// Undo takes back goes with time, and with it the answers move up two rows. With an answer's
/// words just under the pane's foot, one that goes at any moment of the draw reads nothing that
/// wasn't in view (codex-review, #287).
#[test]
fn an_answer_just_under_the_foot_isnt_read_as_a_notice_goes() {
    let (_dir, mut app) = with_comments((150, 40));
    let last = "It saves a read.";
    app.undoable("Comment changed", &[1], |app| {
        app.threads[0].text = "Why is it first?".into();
    });
    answer(&mut app, MID, last);
    let foot = app.dock_panel().unwrap().bottom() - 1;
    app.client_windows = true;
    let row_at = |app: &mut App, top| {
        at_top(app, top);
        row_with(app, &screen(app), last)
    };
    let top = tops()
        .find(|top| row_at(&mut app, *top).is_none() && row_at(&mut app, top + 1) == Some(foot))
        .expect("the words just under the foot");
    app.client_windows = false;
    let (mut under, mut read) = (0, 0);
    for looks in 0..12 {
        app.threads[MID as usize - 1].replies.clear();
        answer(&mut app, MID, last);
        app.comment_undo.looks.set(Some(looks));
        let there = row_at(&mut app, top).is_some();
        app.poll();
        assert_eq!(app.inbox.has(NEWS), !there, "gone after {looks} looks");
        under += usize::from(!there);
        read += usize::from(there);
    }
    assert!(read > 0, "it moves up as the notice goes");
    assert!(under > 0, "and is under the foot till then");
}

/// A picture is looked for by the name its card shows it by: with a verdict before it and no
/// space between, the first frame has the picture, not its name, and has it as its file is by
/// then, though an earlier answer named it too (codex-review, #287).
#[test]
fn a_picture_right_after_a_verdict_is_looked_for_by_its_name() {
    for verdict in ["Addressed:", "Agree:"] {
        let (dir, mut app) = with_comments((150, 40));
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20)));
        app.threads.truncate(1);
        let mut tall = Vec::new();
        for (turn, height) in [80, 40].into_iter().enumerate() {
            let path = dir.path().join("plot.png");
            let color = image::Rgba([200, 30, 30, 255]);
            image::RgbaImage::from_pixel(80, height, color)
                .save(&path)
                .unwrap();
            let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            let later = std::time::Duration::from_secs(10 * (turn as u64 + 1));
            file.set_modified(std::time::SystemTime::now() + later)
                .unwrap();
            app.refresh_tree();
            app.threads[0].replies.clear();
            answer(&mut app, 1, &format!("{verdict}plot.png"));
            // No tick and no input first.
            let grid = screen(&app);
            assert!(
                row_with(&app, &grid, "plot.png").is_none(),
                "{verdict} its name"
            );
            tall.extend(grid.paint.iter().filter_map(|paint| match paint {
                cellix_render::Paint::Image { bounds, .. } => Some(bounds.h),
                _ => None,
            }));
            app.poll();
            assert!(!app.inbox.has("reply:1"), "{verdict} shown whole");
        }
        assert_eq!(tall.len(), 2, "{verdict}");
        assert!(tall[1] < tall[0], "{verdict} as it is now: {tall:?}");
    }
}

/// Not Done answers as Reply does: where nothing is read by being drawn, as in Claude Code's
/// pane, sending it settles the answer it's about, and one that came meanwhile waits
/// (codex-review, #287).
#[test]
fn not_done_answers_the_news_it_was_pressed_on() {
    for another in [false, true] {
        let (_dir, mut app) = with_comments((150, 40));
        app.view.in_pane = true;
        answer(&mut app, MID, "Addressed: fixed");
        app.thread_hit(crate::threads::Hit::NotDone(MID));
        for c in "not yet".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        if another {
            answer(&mut app, MID, "Addressed: now it is");
        }
        app.poll();
        assert!(app.inbox.has(NEWS), "not sent yet");
        app.thread_hit(crate::threads::Hit::Send);
        let replies = &app.threads[MID as usize - 1].replies;
        assert!(
            replies.iter().any(|r| r.text == "Not done: not yet"),
            "{replies:?}"
        );
        assert_eq!(app.inbox.has(NEWS), another);
    }
}

/// An answer that's only a picture is read by the picture, whole to its foot and with nothing
/// over it: not by its name, which stands on the card until the picture is looked for. Where
/// there's none by that name, and in cells, the name is what there is to read.
#[test]
fn an_answer_thats_a_picture_is_read_by_the_picture() {
    let (dir, mut app) = with_comments((150, 40));
    let image = image::RgbaImage::from_pixel(80, 80, image::Rgba([200, 30, 30, 255]));
    image.save(dir.path().join("plot.png")).unwrap();
    // The tree lists it from the start, not once it happens to look.
    app.refresh_tree();
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20)));
    // The place of `words` among the draws of a window that never says it showed one.
    let top_with = |app: &mut App, words: &str| {
        app.client_windows = true;
        let found = tops().find(|top| {
            at_top(app, *top);
            row_with(app, &screen(app), words).is_some()
        });
        app.client_windows = false;
        found.unwrap_or_else(|| panic!("{words} in view"))
    };
    let waits = |app: &mut App, top: usize| {
        at_top(app, top);
        screen(app);
        app.poll();
        app.inbox.has(NEWS)
    };
    // Looked for as the answer comes: its name is all there is, and reads it.
    answer(&mut app, MID, "gone.png");
    let top = top_with(&mut app, "gone.png");
    assert!(!waits(&mut app, top), "there's none");
    // It came while no window showed pictures: its name alone reads nothing till a tick has
    // looked, which asks for a frame, as the draw may be the same as the last.
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));
    app.threads[MID as usize - 1].replies.clear();
    answer(&mut app, MID, "plot.png");
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20)));
    let top = top_with(&mut app, "plot.png");
    assert!(waits(&mut app, top), "its name alone was shown");
    assert!(!app.wants_frame());
    let mark = app.tick_mark();
    app.tick();
    assert!(app.wants_frame());
    assert_ne!(app.tick_mark(), mark);
    let mark = app.tick_mark();
    app.tick();
    assert_eq!(app.tick_mark(), mark, "looked for once");
    app.client_windows = true;
    let picture = |app: &App| {
        let grid = screen(app);
        grid.paint.iter().find_map(|paint| match paint {
            cellix_render::Paint::Image { bounds, .. } => Some(*bounds),
            _ => None,
        })
    };
    let unit = cellix_render::UNIT;
    let panel = app.dock_panel().unwrap();
    let foot = i32::from(panel.bottom()) * unit;
    let mut places = Vec::new();
    for top in tops() {
        at_top(&mut app, top);
        places.push(picture(&app));
    }
    let cut = (places.iter())
        .position(|at| at.is_some_and(|b| b.y + b.h > foot))
        .expect("its foot under the pane's");
    let whole = (places.iter())
        .position(|at| at.is_some_and(|b| b.y > 12 * unit && b.y + b.h < 30 * unit))
        .expect("whole, mid-pane");
    app.client_windows = false;
    assert!(waits(&mut app, cut), "cut at the pane's foot");
    let at = places[whole].unwrap();
    let row = (at.y / unit) as u16;
    app.view.hover_info = Some(("fn cache()".repeat(5), (panel.x, row - 1)));
    assert!(waits(&mut app, whole), "under a card");
    app.view.hover_info = None;
    assert!(!waits(&mut app, whole), "shown");
    // In cells no picture is to come.
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));
    app.threads[MID as usize - 1].replies.clear();
    answer(&mut app, MID, "other.png");
    let top = top_with(&mut app, "other.png");
    assert!(!waits(&mut app, top), "in cells");
}

/// Two answers on one comment: the news is the later one's, and only that one reads it. Lost
/// from the comment, as by an Undo that put back an older comment, its news is read by no
/// other; and deleted by the person, it goes with its reply (codex-review, #287).
#[test]
fn an_answers_news_is_read_by_that_answer_alone() {
    let (dir, mut app) = with_comments((150, 60));
    let (first, second) = ("It saves a read.", "And it halves the wait.");
    let saved = |dir: &std::path::Path| {
        let threads = cellix_review::threads::load(dir).unwrap();
        let thread = threads.into_iter().find(|t| t.id == MID).unwrap();
        thread
            .replies
            .into_iter()
            .map(|r| r.text)
            .collect::<Vec<_>>()
    };
    let see = |app: &mut App, words: &str| {
        app.dock.open = true;
        let there = tops().any(|top| {
            app.client_windows = true;
            at_top(app, top);
            let there = row_with(app, &screen(app), words).is_some();
            app.client_windows = false;
            there
        });
        assert!(there, "{words}");
        screen(app);
        app.poll();
    };
    answer(&mut app, MID, first);
    see(&mut app, first);
    assert!(!app.inbox.has(NEWS));
    let old = app.threads[MID as usize - 1].clone();
    // The second comes with Comments away, and the comment is put back as it was before it.
    app.dock.open = false;
    answer(&mut app, MID, second);
    assert_eq!(saved(dir.path()), [first, second]);
    let new = std::mem::replace(&mut app.threads[MID as usize - 1], old);
    see(&mut app, first);
    assert!(app.inbox.has(NEWS), "the first isn't the second");
    // Nor by a reply the person writes under the first.
    app.thread_hit(super::ThreadHit::Reply(MID));
    assert!(app.answering.is_none());
    app.dock.draft = None;
    // Back on the comment, it's read by its own words.
    app.threads[MID as usize - 1] = new;
    see(&mut app, second);
    assert!(!app.inbox.has(NEWS));
    // Deleting an earlier reply leaves the news with its own; deleting its own takes it.
    app.dock.open = false;
    answer(&mut app, MID, "Then measure it.");
    app.delete_reply(MID, 0);
    app.poll();
    assert!(app.inbox.has(NEWS), "another reply went");
    assert_eq!(saved(dir.path()), [second, "Then measure it."]);
    app.delete_reply(MID, 1);
    app.poll();
    assert!(!app.inbox.has(NEWS), "its own went");
    assert_eq!(saved(dir.path()), [second]);
    // Nothing is kept of it.
    app.tick();
    assert!(app.reply_news.is_empty());
}

/// Two answers in the same words in the same second are two: with the first deleted, brought
/// back by Undo and deleted again, the second's news still waits for the second, and goes
/// with it (codex-review, #287).
#[test]
fn one_of_two_equal_answers_never_settles_the_others_news() {
    let (_dir, mut app) = with_comments((150, 40));
    app.dock.open = false;
    answer(&mut app, MID, "Done.");
    answer(&mut app, MID, "Done.");
    let thread = &mut app.threads[MID as usize - 1];
    thread.replies[1].at = thread.replies[0].at;
    app.delete_reply(MID, 0);
    app.undo_comment();
    assert_eq!(app.threads[MID as usize - 1].replies.len(), 2);
    assert_eq!(app.reply_waiting(MID).map(|(_, n)| n), Some(1));
    app.delete_reply(MID, 0);
    app.poll();
    assert!(app.inbox.has(NEWS), "the second waits");
    app.delete_reply(MID, 0);
    app.poll();
    assert!(!app.inbox.has(NEWS));
}

/// Who wrote it isn't what an answer says: with only that row in view it waits, whatever kind
/// it is, till its words, its verdict or the pill that says it shows; one that shows nothing
/// at all waits for the person (codex-review, #287).
#[test]
fn an_answer_isnt_read_by_its_authors_name() {
    // What each says, what of it shows, and whether that's on rows after its author's.
    let kinds = [
        ("It saves a read.", "It saves a read.", true),
        ("Rewrite: plot.png", "plot.png", true),
        ("Addressed: it's first now.", "It's first now.", true),
        ("Addressed:", "Addressed by Codex", true),
        ("Agree", "Agrees", false),
    ];
    for pixels in [false, true] {
        let (dir, mut app) = with_comments((150, 40));
        let image = image::RgbaImage::from_pixel(80, 80, image::Rgba([200, 30, 30, 255]));
        image.save(dir.path().join("plot.png")).unwrap();
        // The tree lists it from the start, not once it happens to look.
        app.refresh_tree();
        if pixels {
            app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20)));
        }
        for (says, shows, apart) in kinds {
            let (mut author_alone, mut read) = (0, 0);
            for top in tops() {
                app.threads[MID as usize - 1].replies.clear();
                answer(&mut app, MID, says);
                at_top(&mut app, top);
                let grid = screen(&app);
                app.poll();
                let there =
                    row_with(&app, &grid, shows).is_some() || painted_with(&app, &grid, shows);
                assert_eq!(app.inbox.has(NEWS), !there, "{says:?} from {top}, {pixels}");
                let author = (rows_in_pane(&app, &grid).iter())
                    .any(|(_, row)| row.contains("Codex") && !row.contains("Addressed by"));
                author_alone += usize::from(author && !there);
                read += usize::from(there);
            }
            assert!(read > 0, "{says:?}");
            assert_eq!(author_alone > 0, apart, "{says:?}");
        }
    }
}

/// An answer that shows nothing but who wrote it is never read by being drawn, wherever the
/// list stands: it waits till it's answered or let go of (codex-review, #287).
#[test]
fn an_answer_that_shows_nothing_waits_for_the_person() {
    for pixels in [false, true] {
        let (_dir, mut app) = with_comments((150, 40));
        if pixels {
            app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20)));
        }
        answer(&mut app, MID, "Rewrite: ");
        let mut author = 0;
        for top in tops() {
            at_top(&mut app, top);
            let grid = screen(&app);
            author += usize::from(row_with(&app, &grid, "Codex suggests").is_some());
            app.poll();
            assert!(app.inbox.has(NEWS), "from {top}, {pixels}");
        }
        assert!(author > 0, "its author's row was in view");
    }
}

/// In Claude Code's side pane Cellix is drawn with the pane put away too, and isn't told: an
/// answer waits there until the person answers it or lets it go (codex-review, #287).
#[test]
fn in_claude_codes_pane_an_answer_waits_for_the_person() {
    for in_pane in [false, true] {
        let (_dir, mut app) = with_comments((150, 40));
        app.view.in_pane = in_pane;
        let last = "It saves a read.";
        let mut shown = 0;
        answer(&mut app, MID, last);
        for top in tops() {
            at_top(&mut app, top);
            shown += usize::from(row_with(&app, &screen(&app), last).is_some());
            app.poll();
        }
        assert!(shown > 0);
        assert_eq!(app.inbox.has(NEWS), in_pane);
        if in_pane {
            let (occurrence, _) = app.reply_waiting(MID).unwrap();
            assert!(app.inbox.dismiss_shown(NEWS, occurrence));
        }
    }
}

/// Open Thread, in Notifications and from Desktop, brings the comment's card into view and
/// reads nothing itself: its words showing do. Where its file has gone it says so and the
/// answer waits, as one does that came after the row was drawn (codex-review, #287).
#[test]
fn opening_an_answers_thread_shows_it_and_a_missing_file_leaves_it_waiting() {
    // A folder each: a workspace keeps its comments in its own.
    let folder = || {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
        dir
    };
    for size in [(150, 40), (64, 40)] {
        let dir = folder();
        let mut app = App::new(dir.path().to_path_buf(), size);
        commented(&mut app, "note.md", 14);
        answer(&mut app, 14, "It saves a read.");
        // Another answer comes before Open Thread is heard.
        answer(&mut app, 14, "And it halves the wait.");
        app.attend("reply:14");
        assert!(app.inbox.has("reply:14"), "{size:?}: opening reads nothing");
        let text = screen(&app).text();
        assert!(text.contains("And it halves the wait."), "{size:?}: {text}");
        app.poll();
        assert!(!app.inbox.has("reply:14"), "{size:?}: shown");
    }
    let dir = folder();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.threads.push(cellix_review::threads::Thread {
        id: 1,
        file: "gone.md".into(),
        line: 1,
        quote: "The cache goes first.".into(),
        text: "Why first?".into(),
        ..Default::default()
    });
    app.open(&dir.path().join("note.md")).unwrap();
    std::fs::create_dir(dir.path().join("gone.md")).unwrap();
    answer(&mut app, 1, "It saves a read.");
    app.attend("reply:1");
    let text = screen(&app).text();
    assert!(text.contains("Could not open gone.md"), "{text}");
    app.poll();
    assert!(app.inbox.has("reply:1"), "not read");
}

/// Sending a reply reads the answer it was written to. One that came while it was written,
/// and hasn't been in view, waits (codex-review, #287).
#[test]
fn an_answer_that_comes_while_a_reply_is_written_waits_to_be_read() {
    for another in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "The cache goes first.\n").unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.open(&dir.path().join("note.md")).unwrap();
        commented(&mut app, "note.md", 1);
        app.dock.open = true;
        app.dock.show_comments();
        answer(&mut app, 1, "It saves a read.");
        // Nothing is drawn from here on, so nothing is read by being seen.
        app.thread_hit(crate::threads::Hit::Reply(1));
        app.handle(Event::Key(KeyEvent::plain(Key::Char('y'))));
        if another {
            answer(&mut app, 1, "And it halves the wait.");
        }
        app.thread_hit(crate::threads::Hit::Send);
        let thread = &app.threads[0];
        assert!(thread.replies.iter().any(|r| r.text == "y"), "{thread:?}");
        assert_eq!(app.inbox.has("reply:1"), another);
    }
}
