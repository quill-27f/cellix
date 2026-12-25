//! What needs the person is counted once, from one list, and every place that says how many
//! reads it: the status bar's "An agent needs you", the bell, the Notifications tab, the
//! workspace's tile and the Agents icon's alert (to-do 65). The bell said 2 beside a bar that
//! said 1, and Notifications 3, each having worked its own count out.

use cellix_agent::{AgentEvent, AgentState, Request};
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
    use cellix_input::{Event, Key, KeyEvent};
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
