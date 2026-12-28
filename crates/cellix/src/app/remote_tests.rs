//! Reviewing a remote doc, driven through the App's input and read off the Grid it draws. The
//! agent is a stand-in for Claude Code on a PATH of its own, which writes down its arguments,
//! its input and whether it was told it's a side run, and prints what the real one prints for
//! each run in turn. Claude Code's config is a made-up one in a folder of the test's: no test
//! here reads the person's own, runs a real agent or reaches a network.

mod state;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use cellix_review::threads::{Remote, Sent};
use serde_json::json;
use tempfile::TempDir;

use super::{App, Overlay};
use crate::remote;

/// How long a test waits for a stand-in, on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(120);
const LINK: &str = "https://docs.example/d/queue-launch";
const SERVER: &str = "team-docs";
/// The doc as the doc tool has it.
const DOC: &str = "# Queue service launch\n\n## Traffic and capacity\n\nAt launch the service \
takes the order events. We expect three times last year's peak in the first holiday week.\n\n\
Each partition is drained by one consumer, so a slow consumer holds back every event behind \
it.\n";

/// What the doc tool says of the doc: its text, and Priya's comment with Sam's reply, with
/// what else `more` adds.
fn read_answer(more: serde_json::Value) -> String {
    read_with_replies(more, json!([]))
}

/// The same, with `replies` after Sam's under Priya's comment.
fn read_with_replies(more: serde_json::Value, replies: serde_json::Value) -> String {
    let mut under = vec![json!({"id": "r1", "author": "Sam",
        "text": "Last year's growth on the same week.", "at": "2026-11-24T10:30:00Z"})];
    if let Some(replies) = replies.as_array() {
        under.extend(replies.iter().cloned());
    }
    let mut comments = vec![json!({
        "id": "c1",
        "author": "Priya",
        "quote": "three times last year's peak",
        "text": "Where does 3x come from?",
        "at": "2026-11-24T09:30:00Z",
        "resolved": false,
        "replies": under,
    })];
    if let Some(more) = more.as_array() {
        comments.extend(more.iter().cloned());
    }
    json!({
        "title": "Queue service launch",
        "link": LINK,
        "version": 12,
        "markdown": DOC,
        "comments": comments,
    })
    .to_string()
}

/// What Claude Code prints for a run that answers `answer`: its session, a call of the doc
/// tool, and its result.
fn printed(answer: &str) -> Vec<String> {
    vec![
        json!({"type": "system", "subtype": "init", "session_id": "remote-1"}).to_string(),
        json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": "mcp__team-docs__read", "input": {}}]}})
        .to_string(),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": answer})
            .to_string(),
    ]
}

/// A project, with Claude Code's config in a home of its own naming two MCP servers, and the
/// App finding command lines only in its `bin` folder.
fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(
        home.join(".claude.json"),
        r#"{"mcpServers":{"team-docs":{"command":"docs-mcp"},"tracker":{"command":"t"}}}"#,
    )
    .unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (210, 46));
    app.side_path = Some(bin.into_os_string());
    let env = HashMap::from([("HOME".to_string(), home.display().to_string())]);
    app.remote.env = Some(env);
    // As a window on the folder reads what was kept before it writes.
    app.restore_state();
    (dir, app)
}

/// A stand-in for `claude`: each run writes its arguments, one a line, its input and whether
/// it was told it's a side run, then prints its run's lines, `claude.out.<run>`.
fn stand_in(dir: &Path) {
    stand_in_for(dir, "claude");
}

/// The same stand-in under another command line's name, `codex` or `gemini`, keeping its own
/// record of each run.
fn stand_in_for(dir: &Path, program: &str) {
    let bin = dir.join("bin");
    let record = bin.join(program);
    let script = format!(
        "#!/bin/sh\n\
         n=$(/bin/cat '{rec}.runs' 2>/dev/null || echo 0); n=$((n + 1)); echo $n > '{rec}.runs'\n\
         printf '%s\\n' \"$@\" > '{rec}.args.'$n\n\
         printf '%s' \"$CELLIX_SIDE_QUESTION\" > '{rec}.side.'$n\n\
         /bin/cat > '{rec}.prompt.'$n\n\
         while IFS= read -r line; do printf '%s\\n' \"$line\"; done < '{rec}.out.'$n\n",
        rec = record.display(),
    );
    crate::test_program::write_program(&record, script).unwrap();
}

/// What the stand-in prints on its `run`th run.
fn answers(dir: &Path, run: usize, lines: &[String]) {
    answers_for(dir, "claude", run, lines);
}

fn answers_for(dir: &Path, program: &str, run: usize, lines: &[String]) {
    let out = dir.join("bin").join(format!("{program}.out.{run}"));
    fs::write(out, lines.join("\n") + "\n").unwrap();
}

fn given(dir: &Path, run: usize) -> (Vec<String>, String, String) {
    given_for(dir, "claude", run)
}

fn given_for(dir: &Path, program: &str, run: usize) -> (Vec<String>, String, String) {
    let base = dir.join("bin").join(program);
    let read = |what: &str| {
        fs::read_to_string(format!("{}.{what}.{run}", base.display())).unwrap_or_default()
    };
    let args = read("args").lines().map(str::to_string).collect();
    (args, read("prompt"), read("side"))
}

fn runs(dir: &Path) -> usize {
    runs_of(dir, "claude")
}

fn runs_of(dir: &Path, program: &str) -> usize {
    let file = dir.join("bin").join(format!("{program}.runs"));
    fs::read_to_string(file)
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

/// The values a run's arguments give a flag, each time it's given.
fn values<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.iter()
        .zip(args.iter().skip(1))
        .filter(|(a, _)| a.as_str() == flag)
        .map(|(_, v)| v.as_str())
        .collect()
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn click(app: &mut App, x: u16, y: u16) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: x as f32,
            fine_y: y as f32 + 0.5,
            mods: Mods::default(),
        }));
    }
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
}

fn key(app: &mut App, key: Key) {
    app.handle(Event::Key(KeyEvent::plain(key)));
}

fn find(grid: &Grid, text: &str) -> (u16, u16) {
    find_from(grid, text, 0).unwrap_or_else(|| panic!("{text:?} not on screen:\n{}", grid.text()))
}

fn find_from(grid: &Grid, text: &str, from: u16) -> Option<(u16, u16)> {
    (from..grid.height()).find_map(|y| {
        let row = grid.row_text(y);
        row.find(text).map(|i| (row[..i].chars().count() as u16, y))
    })
}

/// Presses the button that says `words` first under the card that says `card`: on the card,
/// or in the menu its "⋯" opens, where the reviewer's own card on a page keeps Validate,
/// Polish, Copy, Edit and Delete.
fn press_on_card(app: &mut App, card: &str, words: &str) {
    let grid = screen(app);
    let (_, top) = find(&grid, card);
    // The card's last row of buttons: the first under its words with a "⋯" or Reply.
    let deck = (top..grid.height()).find(|y| {
        let row = grid.row_text(*y);
        row.contains('\u{22ef}') || row.contains("Reply")
    });
    if let Some((x, y)) = find_from(&grid, words, top).filter(|(_, y)| deck.is_none_or(|d| *y <= d))
    {
        click(app, x + 1, y);
        return;
    }
    let menu = deck.filter(|d| grid.row_text(*d).contains('\u{22ef}'));
    let menu = menu.unwrap_or_else(|| panic!("no {words:?} under {card:?}:\n{}", grid.text()));
    let row = grid.row_text(menu);
    let more = row[..row.find('\u{22ef}').unwrap()].chars().count() as u16;
    click(app, more, menu);
    let grid = screen(app);
    let (x, y) = find_from(&grid, words, menu)
        .or_else(|| find_from(&grid, words, 0))
        .unwrap_or_else(|| panic!("no {words:?} in the menu:\n{}", grid.text()));
    click(app, x + 1, y);
}

/// Presses `words` on the first row under the card that says `card` that also says `beside`:
/// a button among others whose words another's contain ("Reply" in "Post Reply").
fn press_beside(app: &mut App, card: &str, beside: &str, words: &str) {
    let grid = screen(app);
    let (_, top) = find(&grid, card);
    let (_, y) = find_from(&grid, beside, top)
        .unwrap_or_else(|| panic!("no {beside:?} under {card:?}:\n{}", grid.text()));
    let row = grid.row_text(y);
    let at = row
        .find(words)
        .unwrap_or_else(|| panic!("no {words:?} in {row}"));
    click(app, row[..at].chars().count() as u16 + 1, y);
}

/// Polls until `done` holds.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        app.poll();
        if done(app) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "never {what}:\n{}",
            screen(app).text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Polls until the screen shows `want`.
fn shows(app: &mut App, want: &str) -> Grid {
    until(app, &format!("showed {want:?}"), |app| {
        screen(app).text().contains(want)
    });
    screen(app)
}

/// Selects `words` in the doc in front, as a drag over them does.
fn select(app: &mut App, words: &str) {
    select_nth(app, words, 0);
}

/// Place the fixture's selection in the editor that actually handles Add Comment.
fn select_range(app: &mut App, start: usize, end: usize) {
    let state = app.route.enabled();
    if state {
        let _ = screen(app);
    }
    let editor = app.editor_mut().unwrap();
    if state {
        let rope = editor.buffer.rope();
        let place = |at| {
            let line = rope.char_to_line(at);
            (line as u32, at - rope.line_to_char(line))
        };
        let (file, from, to) = (editor.object, place(start), place(end));
        app.route.select_in_file(file, from, to);
    } else {
        editor.selections.set_single(cellix_core::Selection {
            anchor: start,
            head: end,
            goal: None,
        });
    }
}

/// A comment of the reviewer's on `words`, saved as Enter saves it.
fn comment(app: &mut App, words: &str, text: &str) {
    select(app, words);
    app.run(Command::AddComment);
    typed(app, text);
    key(app, Key::Enter);
}

fn thread_saying<'a>(app: &'a App, text: &str) -> &'a cellix_review::Thread {
    app.threads
        .iter()
        .find(|t| t.text == text)
        .unwrap_or_else(|| panic!("no comment {text:?} on screen:\n{}", screen(app).text()))
}

fn state_of(app: &App, text: &str) -> Option<Sent> {
    thread_saying(app, text)
        .remote
        .as_ref()
        .map(|r| r.state.clone())
}

/// The person's own thread saying `text`, not one read from elsewhere that says the same.
fn ours<'a>(app: &'a App, text: &str) -> &'a cellix_review::Thread {
    app.threads
        .iter()
        .find(|t| t.text == text && t.author.is_empty())
        .unwrap_or_else(|| panic!("no thread of the person's saying {text:?}"))
}

fn ours_state(app: &App, text: &str) -> Option<Sent> {
    ours(app, text).remote.as_ref().map(|r| r.state.clone())
}

fn show_comments(app: &mut App) {
    if app.route.enabled() {
        let _ = screen(app);
        if visible_comments(app).is_none() {
            app.run(Command::ShowComments);
        }
    } else {
        app.dock.open = true;
        app.dock.show_comments();
    }
}

fn visible_comments(app: &App) -> Option<usize> {
    app.route.window(|w| w.shown_comments()).unwrap_or_else(|| {
        app.dock
            .showing(crate::dock::Front::Comments)
            .then(|| app.dock.comment_count.get())
    })
}

// A file opened directly on the workspace may still be a background
// tab in this state window. Select it before typing or undoing its edits.
fn focus_file(app: &mut App, path: &std::path::Path) {
    if app.route.enabled() {
        let _ = screen(app);
        let index = app
            .editors
            .iter()
            .position(|editor| editor.buffer.path() == Some(path))
            .unwrap();
        assert!(index < 8);
        app.run(Command::ShowTab((index + 1) as u8));
        let _ = screen(app);
    } else {
        app.dock.focused = false;
    }
}

// Opening a cached review from the fixture sets up the App's tabs. A state
// window chooses its own active tab and side pane independently of the App.
fn open_cached(app: &mut App, slug: &str) {
    app.open_remote(slug);
    if app.route.enabled() {
        let path = app.workspace.root().join(remote::doc_file(slug));
        focus_file(app, &path);
        if visible_comments(app).is_none() {
            app.run(Command::ShowComments);
        }
    }
}

/// The doc read as the palette reads it, the server picked already.
fn read_doc(dir: &Path, app: &mut App) {
    app.settings.remote_docs_mcp = Some(SERVER.to_string());
    answers(dir, 1, &printed(&read_answer(json!([]))));
    app.run(Command::ReviewRemoteDoc);
    typed(app, LINK);
    key(app, Key::Enter);
    shows(app, "From team-docs, read by Claude Code");
}

/// The palette's Review Remote Doc… asks for a link, and the first time, which of Claude
/// Code's MCP servers the doc tool is: its user config's, read and never written. Claude Code
/// then runs once in the background as a side run, allowed that server's tools and no other's,
/// refused its own that change things, told the link and to read only. The doc is written under
/// `.cellix/remote` and opens as a page, its tab named by its title; the strip under the tabs
/// says where it's from, its version and how many comments are others', with Sync and Open in
/// Browser; Priya's comment is a thread under her name with Sam's reply, and nothing is posted.
#[test]
fn a_remote_doc_is_read_through_its_mcp_server_and_opens_as_a_page() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    answers(dir.path(), 1, &printed(&read_answer(json!([]))));
    let config = dir.path().join("home/.claude.json");
    let before = fs::read_to_string(&config).unwrap();
    app.run(Command::ReviewRemoteDoc);
    typed(&mut app, LINK);
    key(&mut app, Key::Enter);
    // The first time, it asks which server the doc tool is.
    let grid = screen(&app);
    assert!(
        grid.text().contains("READ REMOTE DOCS THROUGH"),
        "{}",
        grid.text()
    );
    assert!(grid.text().contains("tracker"), "{}", grid.text());
    assert_eq!(runs(dir.path()), 0, "nothing runs till it's picked");
    let (x, y) = find(&grid, SERVER);
    click(&mut app, x + 1, y);
    assert_eq!(app.settings.remote_docs_mcp.as_deref(), Some(SERVER));
    let grid = shows(&mut app, "From team-docs, read by Claude Code");

    // The stand-in ran, once, as a side run allowed only the doc tool's server.
    assert_eq!(runs(dir.path()), 1);
    let (args, prompt, side) = given(dir.path(), 1);
    assert_eq!(side, "1");
    assert_eq!(values(&args, "--allowedTools"), ["mcp__team-docs__*"]);
    let refused = values(&args, "--disallowedTools").join(",");
    assert!(refused.contains("mcp__tracker__*"), "{refused}");
    assert!(
        refused.contains("Write") && refused.contains("Bash"),
        "{refused}"
    );
    assert_eq!(values(&args, "--tools"), [""]);
    assert!(
        !args
            .iter()
            .any(|a| a.contains("dangerously") || a.contains("bypass"))
    );
    assert!(prompt.contains(LINK), "{prompt}");
    assert!(prompt.contains("Use only the tools that read"), "{prompt}");
    assert!(prompt.contains("team-docs"), "{prompt}");
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        before,
        "read, never written"
    );

    // Written under .cellix/remote, kept out of git.
    let slug = remote::slug(LINK);
    let folder = dir.path().join(remote::FOLDER).join(&slug);
    assert_eq!(fs::read_to_string(folder.join("doc.md")).unwrap(), DOC);
    let meta = remote::load(dir.path(), &slug).unwrap();
    assert_eq!(
        (meta.title.as_str(), meta.version.as_str()),
        ("Queue service launch", "12")
    );
    assert_eq!((meta.server.as_str(), meta.others), (SERVER, 1));
    assert_eq!(
        fs::read_to_string(dir.path().join(remote::FOLDER).join(".gitignore")).unwrap(),
        "*\n"
    );

    // Its tab goes by its title, and the strip says where it's from.
    assert!(
        grid.row_text(0).contains("Queue service launch"),
        "{}",
        grid.row_text(0)
    );
    let strip = grid.row_text(1);
    for words in ["synced just now", "Sync", "Open in Browser"] {
        assert!(strip.contains(words), "{words:?} in {strip}");
    }
    // Beside the comments a narrow strip drops the version, then the count, whole; with the
    // pane closed it has room for all.
    assert!(
        !strip.contains("vers") || strip.contains("version 12"),
        "{strip}"
    );
    app.run(Command::ShowComments);
    let strip = screen(&app).row_text(1);
    for words in ["version 12", "synced just now", "1 comment from others"] {
        assert!(strip.contains(words), "{words:?} in {strip}");
    }
    app.run(Command::ShowComments);
    let editor = app.editors.get(app.active()).unwrap();
    assert!(editor.rendered && editor.buffer.read_only);

    // Priya's comment, under her name, with Sam's reply, to answer or ask about.
    let text = grid.text();
    for words in [
        "Priya · in the doc",
        "Where does 3x come from?",
        "Sam",
        "Others: 1",
    ] {
        assert!(text.contains(words), "{words:?} in\n{text}");
    }
    let priya = thread_saying(&app, "Where does 3x come from?");
    assert_eq!(priya.author, "Priya");
    assert_eq!(priya.remote, Some(Remote::posted("c1", 1_795_512_600)));
    assert_eq!(priya.replies[0].author, "Sam");
    assert!(
        !priya.waiting(),
        "someone's comment isn't handed to the agent here"
    );
    assert!(text.contains("Reply") && text.contains("Ask Agent") && text.contains("Open in Doc"));
    assert!(
        !text.contains("Post to Doc"),
        "nothing of the reviewer's yet"
    );

    // The next run restores it as the tab it was, from the session, title and strip and all.
    app.keep_state().unwrap();
    let mut again = App::new(dir.path().to_path_buf(), (210, 46));
    again.restore_state();
    let grid = screen(&again);
    assert!(
        grid.row_text(0).contains("Queue service launch"),
        "{}",
        grid.row_text(0)
    );
    assert!(
        grid.row_text(1).contains("From team-docs"),
        "{}",
        grid.row_text(1)
    );
    assert_eq!(runs(dir.path()), 1, "nothing ran again");
}

/// The reviewer's comments on a remote doc are drafts. Neither Enter nor Sync posts one: Sync
/// reads the doc again, bringing in a new comment and reply by id and leaving the drafts as
/// they were. One press on a card's Post to Doc posts that comment, and only it, once: the
/// agent is told its quote and words, allowed only the doc tool's server, and the card says
/// Posted with the doc's id kept; the other draft is still one. A later Sync finds the posted
/// one by its id and adds nothing twice.
#[test]
fn a_draft_is_posted_only_by_its_own_press_and_only_once() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    comment(
        &mut app,
        "slow consumer",
        "What happens when one consumer is slow?",
    );
    comment(&mut app, "holiday week", "Which week exactly?");
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("Draft, not posted yet"), "{text}");
    assert!(
        text.contains("Save") || text.contains("Post to Doc"),
        "{text}"
    );
    assert_eq!(text.matches("Post to Doc").count(), 2, "{text}");
    assert_eq!(state_of(&app, "Which week exactly?"), Some(Sent::Draft));
    assert_eq!(runs(dir.path()), 1, "saving a draft posts nothing");

    // Sync reads again and posts nothing.
    let synced = read_with_replies(
        json!([
            {"id": "c2", "author": "Sam", "quote": "drained by one consumer",
             "text": "Is one consumer enough?", "at": 1_795_500_000},
        ]),
        json!([{"id": "r2", "author": "Priya", "text": "Thanks."}]),
    );
    answers(dir.path(), 2, &printed(&synced));
    let (x, y) = find(&screen(&app), "Sync");
    click(&mut app, x + 1, y);
    shows(&mut app, "Is one consumer enough?");
    until(&mut app, "synced", |app| app.remote.reading.is_none());
    assert_eq!(runs(dir.path()), 2);
    let (args, prompt, _) = given(dir.path(), 2);
    assert!(prompt.contains("read the document"), "{prompt}");
    assert_eq!(values(&args, "--allowedTools"), ["mcp__team-docs__*"]);
    assert_eq!(
        thread_saying(&app, "Where does 3x come from?")
            .replies
            .len(),
        2
    );
    for draft in [
        "What happens when one consumer is slow?",
        "Which week exactly?",
    ] {
        assert_eq!(state_of(&app, draft), Some(Sent::Draft), "{draft}");
    }

    // One press posts that comment alone.
    answers(dir.path(), 3, &printed(r#"{"id": "c-41"}"#));
    press_on_card(
        &mut app,
        "What happens when one consumer is slow?",
        "Post to Doc",
    );
    until(&mut app, "posted", |app| {
        matches!(
            state_of(app, "What happens when one consumer is slow?"),
            Some(Sent::Posted { .. })
        )
    });
    assert_eq!(runs(dir.path()), 3);
    let (args, prompt, _) = given(dir.path(), 3);
    assert_eq!(values(&args, "--allowedTools"), ["mcp__team-docs__*"]);
    assert!(
        prompt.contains("What happens when one consumer is slow?"),
        "{prompt}"
    );
    assert!(prompt.contains("Quoted words: slow consumer"), "{prompt}");
    assert!(
        prompt.contains("Before adding, check whether this same comment"),
        "{prompt}"
    );
    assert!(
        prompt.contains("Otherwise add only this comment, once"),
        "{prompt}"
    );
    assert!(!prompt.contains("Which week exactly?"), "{prompt}");
    let posted = thread_saying(&app, "What happens when one consumer is slow?");
    assert_eq!(posted.remote.as_ref().unwrap().id, "c-41");
    let text = screen(&app).text();
    assert!(text.contains("Posted just now"), "{text}");
    assert_eq!(text.matches("Post to Doc").count(), 1, "{text}");
    assert_eq!(state_of(&app, "Which week exactly?"), Some(Sent::Draft));
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(runs(dir.path()), 3, "posted once");

    // A later Sync finds it by its id: nothing twice, the draft still a draft.
    let count = app.threads.len();
    let mine = json!([
        {"id": "c2", "author": "Sam", "quote": "drained by one consumer",
         "text": "Is one consumer enough?"},
        {"id": "c-41", "author": "Reviewer", "quote": "slow consumer",
         "text": "What happens when one consumer is slow?"},
    ]);
    answers(dir.path(), 4, &printed(&read_answer(mine)));
    let (x, y) = find(&screen(&app), "Sync");
    click(&mut app, x + 1, y);
    until(&mut app, "synced again", |app| {
        runs(dir.path()) == 4 && app.remote.reading.is_none()
    });
    assert_eq!(app.threads.len(), count);
    assert!(
        thread_saying(&app, "What happens when one consumer is slow?")
            .author
            .is_empty()
    );
    assert_eq!(state_of(&app, "Which week exactly?"), Some(Sent::Draft));
}

/// A post the doc tool refuses keeps the draft as it was and says why on its card, a sign-in
/// that ran out in words that say what to do, with Retry and Copy; Copy puts its words on the
/// clipboard, and Retry posts it.
#[test]
fn a_failed_post_keeps_the_draft_and_says_why() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let words = "What happens when one consumer is slow?";
    comment(&mut app, "slow consumer", words);
    answers(
        dir.path(),
        2,
        &printed(r#"{"error": "Your session has expired. Please sign in again."}"#),
    );
    press_on_card(&mut app, words, "Post to Doc");
    until(&mut app, "failed", |app| {
        matches!(state_of(app, words), Some(Sent::Failed { .. }))
    });
    assert_eq!(
        state_of(&app, words),
        Some(Sent::Failed {
            why: remote::SIGN_IN_AGAIN.to_string()
        })
    );
    assert_eq!(
        thread_saying(&app, words).text,
        words,
        "the draft is as it was"
    );
    let text = screen(&app).text();
    assert!(text.contains("Not posted"), "{text}");
    assert!(text.contains("asked to sign in again"), "{text}");
    assert!(text.contains("Retry"), "{text}");
    press_on_card(&mut app, words, "Copy");
    assert_eq!(app.view.outgoing_clipboard.as_deref(), Some(words));
    if !app.route.enabled() {
        assert_eq!(app.clipboard, words);
    }
    assert_eq!(runs(dir.path()), 2);
    answers(dir.path(), 3, &printed(r#"{"id": "c-7"}"#));
    press_beside(&mut app, words, "Copy", "Retry");
    until(&mut app, "posted", |app| {
        matches!(state_of(app, words), Some(Sent::Posted { .. }))
    });
    assert_eq!(runs(dir.path()), 3);
}

/// Polish has the agent, with no tools at all, make a draft short, clear and kind, told its
/// words, its quote and the paragraph round them. The suggestion shows under the draft with
/// the words counted, after and before; Use This takes it as the draft's words, still a draft,
/// and Keep Mine leaves the draft as it was. Polish posts nothing.
#[test]
fn polish_suggests_a_shorter_draft_to_use_or_not() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let long = "I think this is a problem because if one consumer gets slow for whatever reason \
                then all of the events behind it are going to wait, and the doc doesn't say \
                what happens then or how we'd notice.";
    comment(&mut app, "slow consumer", long);
    let short = "One slow consumer stalls its partition. How is that detected, and does the \
                 two-second shed cover it?";
    answers(dir.path(), 2, &printed(short));
    press_on_card(&mut app, "Draft, not posted yet", "Polish");
    let text = shows(&mut app, "Use This").text();
    let (args, prompt, side) = given(dir.path(), 2);
    assert_eq!(side, "1");
    assert_eq!(values(&args, "--tools"), [""]);
    assert!(
        args.contains(&"--strict-mcp-config".to_string()),
        "{args:?}"
    );
    assert!(values(&args, "--allowedTools").is_empty(), "{args:?}");
    assert!(prompt.contains("short, clear and kind"), "{prompt}");
    assert!(prompt.contains(long), "{prompt}");
    assert!(
        prompt.contains("Each partition is drained by one consumer"),
        "{prompt}"
    );
    assert!(text.contains("Polished"), "{text}");
    assert!(text.contains("Claude Code · 17 words, from 38"), "{text}");
    assert!(text.contains("Keep Mine"), "{text}");
    assert_eq!(thread_saying(&app, long).text, long);

    // Keep Mine leaves the draft; asked again, Use This takes the suggestion.
    press_on_card(&mut app, "Polished", "Keep Mine");
    assert!(!screen(&app).text().contains("Use This"));
    assert_eq!(thread_saying(&app, long).text, long);
    answers(dir.path(), 3, &printed(short));
    press_on_card(&mut app, "Draft, not posted yet", "Polish");
    shows(&mut app, "Use This");
    press_on_card(&mut app, "Polished", "Use This");
    assert_eq!(state_of(&app, short), Some(Sent::Draft), "still a draft");
    assert_eq!(runs(dir.path()), 3, "nothing posted");
}

/// A reply the reviewer writes on any thread, someone else's or their own posted one, is a
/// draft with its own Post Reply, posted one by one: a press posts that reply alone, under the
/// doc's id of its comment. End Review asks, then takes the doc's folder, its tab and its
/// comments off this machine.
#[test]
fn replies_post_one_by_one_and_end_review_takes_the_doc_away() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    press_beside(&mut app, "Where does 3x come from?", "Ask Agent", "Reply");
    typed(&mut app, "Can we link the growth numbers?");
    key(&mut app, Key::Enter);
    press_beside(&mut app, "Where does 3x come from?", "Ask Agent", "Reply");
    typed(&mut app, "And last year's peak itself?");
    key(&mut app, Key::Enter);
    let thread = thread_saying(&app, "Where does 3x come from?");
    let drafts: Vec<_> = thread
        .replies
        .iter()
        .filter(|r| r.author == "You")
        .collect();
    assert_eq!(drafts.len(), 2);
    assert!(drafts.iter().all(|r| r.remote == Some(Remote::draft())));
    let text = screen(&app).text();
    assert_eq!(text.matches("Post Reply").count(), 2, "{text}");
    assert_eq!(runs(dir.path()), 1, "nothing posted by writing");

    answers(dir.path(), 2, &printed(r#"{"id": "r-9"}"#));
    press_on_card(&mut app, "Can we link the growth numbers?", "Post Reply");
    until(&mut app, "posted the reply", |app| {
        let thread = thread_saying(app, "Where does 3x come from?");
        thread.replies.iter().any(|r| {
            r.text == "Can we link the growth numbers?"
                && matches!(
                    r.remote.as_ref().map(|r| &r.state),
                    Some(Sent::Posted { .. })
                )
        })
    });
    let (_, prompt, _) = given(dir.path(), 2);
    assert!(prompt.contains("comment whose id is c1"), "{prompt}");
    assert!(
        prompt.contains("Can we link the growth numbers?"),
        "{prompt}"
    );
    assert!(!prompt.contains("last year's peak itself"), "{prompt}");
    let thread = thread_saying(&app, "Where does 3x come from?");
    let other = thread
        .replies
        .iter()
        .find(|r| r.text == "And last year's peak itself?")
        .unwrap();
    assert_eq!(
        other.remote,
        Some(Remote::draft()),
        "the other is still a draft"
    );
    assert_eq!(screen(&app).text().matches("Post Reply").count(), 1);
    assert_eq!(runs(dir.path()), 2);

    // End Review asks first, then takes it all away.
    let slug = remote::slug(LINK);
    let folder = dir.path().join(remote::FOLDER).join(&slug);
    let strip = screen(&app).row_text(1);
    let at = strip
        .find('\u{22ef}')
        .unwrap_or_else(|| panic!("no menu in {strip}"));
    click(&mut app, strip[..at].chars().count() as u16, 1);
    let (x, y) = find(&screen(&app), "End Review");
    click(&mut app, x + 1, y);
    let grid = screen(&app);
    assert!(grid.text().contains("End this review?"), "{}", grid.text());
    assert!(folder.is_dir(), "nothing gone before it's agreed to");
    assert!(
        grid.text().contains("1 draft reply"),
        "an unsent reply is a draft too: {}",
        grid.text()
    );
    let (x, y) = find(&grid, "End Review");
    if app.route.enabled() {
        std::thread::sleep(super::DIALOG_ARM);
    }
    click(&mut app, x + 1, y);
    assert!(!folder.exists());
    let file = remote::doc_file(&slug);
    assert!(app.threads.iter().all(|t| t.file != file));
    assert!(!screen(&app).row_text(0).contains("Queue service launch"));
    assert_eq!(runs(dir.path()), 2);
}

/// Closing a remote doc's tab closes its review: the comments of the doc leave the Comments
/// tab with it, and the count follows (the person's report for 0.39.2). Nothing is lost: they
/// are still kept, and reopening the doc shows them again.
#[test]
fn closing_a_remote_docs_tab_takes_its_comments_out_of_the_comments_tab() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    // An unsent draft of the reviewer's beside Priya's comment.
    comment(&mut app, "Each partition is drained", "Needs a source.");
    // The pane opens on the Comments tab beside a doc under review.
    let text = screen(&app).text();
    assert!(visible_comments(&app).is_some(), "{text}");
    assert!(
        text.contains("Priya") && text.contains("Needs a source."),
        "{text}"
    );
    assert_eq!(visible_comments(&app), Some(2));
    app.run(Command::CloseTab);
    let text = screen(&app).text();
    // Out of sight, so the status line says the draft is kept and how to send it.
    assert!(
        text.contains("1 unsent comment kept: open the review again to send it"),
        "{text}"
    );
    assert!(
        !text.contains("Where does 3x come from?") && !text.contains("Needs a source."),
        "the comments stay after their tab is closed:\n{text}"
    );
    assert_eq!(visible_comments(&app), Some(0), "the count follows");
    assert!(text.contains("Open a file to add a comment."), "{text}");
    assert!(!text.contains("Select text, then press Comment."), "{text}");
    // Kept, not ended, sent or resolved: the draft is still a draft, nothing was posted.
    let file = remote::doc_file(&remote::slug(LINK));
    assert_eq!(app.threads.iter().filter(|t| t.file == file).count(), 2);
    assert_eq!(ours_state(&app, "Needs a source."), Some(Sent::Draft));
    assert!(app.threads.iter().all(|t| !t.resolved));
    assert_eq!(runs(dir.path()), 1, "closing posts nothing");
    // A second window with the doc still open keeps them where it has them.
    let mut other = App::new(dir.path().to_path_buf(), (210, 46));
    open_cached(&mut other, &remote::slug(LINK));
    assert!(screen(&other).text().contains("Where does 3x come from?"));
    assert_eq!(visible_comments(&other), Some(2));
    // Reopening shows them again.
    open_cached(&mut app, &remote::slug(LINK));
    let text = screen(&app).text();
    assert!(
        text.contains("Where does 3x come from?") && text.contains("Needs a source."),
        "{text}"
    );
    assert_eq!(visible_comments(&app), Some(2));
}

/// Closing a remote doc says how many unsent comments it keeps, a reply's draft counted, and
/// nothing where there are none: they are out of sight once its tab is closed.
#[test]
fn closing_a_remote_doc_says_how_many_unsent_comments_it_keeps() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    app.run(Command::CloseTab);
    let text = screen(&app).text();
    assert!(!text.contains("unsent"), "no drafts, nothing said: {text}");
    open_cached(&mut app, &remote::slug(LINK));
    press_beside(&mut app, "Where does 3x come from?", "Ask Agent", "Reply");
    typed(&mut app, "A reply to send.");
    key(&mut app, Key::Enter);
    comment(&mut app, "Each partition is drained", "Needs a source.");
    app.run(Command::CloseTab);
    let text = screen(&app).text();
    assert!(
        text.contains("2 unsent comments kept: open the review again to send them"),
        "{text}"
    );
}

/// As the board has them: someone's name on a remote card stands bold in the words' colour,
/// theirs and their reply's, while the reviewer's "You" doesn't; the menu that picks the MCP
/// server has a row lit for Enter, the one in use or the first; and Post to Doc and Copy carry
/// their marks, a plane and two sheets, before their words, which still press the same.
#[test]
fn a_remote_cards_names_menu_and_marks_stand_as_the_board_has_them() {
    use cellix_render::{Icon, Paint};
    let (dir, mut app) = project();
    stand_in(dir.path());
    // The menu, before anything is picked: its first server lit.
    answers(dir.path(), 1, &printed(&read_answer(json!([]))));
    app.run(Command::ReviewRemoteDoc);
    typed(&mut app, LINK);
    key(&mut app, Key::Enter);
    let _ = screen(&app);
    let lit = app
        .route
        .window(|w| w.menu.as_ref().and_then(|menu| menu.selected))
        .unwrap_or(match &app.view.overlay {
            super::Overlay::Menu(menu) => menu.selected,
            _ => None,
        });
    assert_eq!(lit, Some(1), "the first server, under the heading");
    // Enter takes it: the row is lit for the keys as well as shown.
    key(&mut app, Key::Enter);
    assert_eq!(app.settings.remote_docs_mcp.as_deref(), Some(SERVER));
    shows(&mut app, "From team-docs, read by Claude Code");
    comment(
        &mut app,
        "slow consumer",
        "What happens when one consumer is slow?",
    );

    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let texts: Vec<(&str, bool)> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text { text, font, .. } => Some((text.as_str(), font.bold)),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&("Priya", true)), "{texts:?}");
    assert!(texts.contains(&("Sam", true)), "{texts:?}");
    assert!(
        !texts.iter().any(|(t, bold)| t.starts_with("You") && *bold),
        "{texts:?}"
    );
    let icons: Vec<Icon> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Icon { icon, .. } => Some(*icon),
            _ => None,
        })
        .collect();
    assert!(icons.contains(&Icon::Send), "{icons:?}");
    assert!(icons.contains(&Icon::Copy), "{icons:?}");
    assert!(texts.contains(&("Post to Doc", false)), "{texts:?}");

    // On cells, no marks and the same words, and a press on Copy still copies.
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));
    press_on_card(&mut app, "What happens when one consumer is slow?", "Copy");
    let copied = "What happens when one consumer is slow?";
    assert_eq!(app.view.outgoing_clipboard.as_deref(), Some(copied));
    if !app.route.enabled() {
        assert_eq!(app.clipboard, copied);
    }
}

/// What Codex prints for a run that answers `answer`: its thread, its message, its turn's end.
fn codex_printed(answer: &str) -> Vec<String> {
    vec![
        json!({"type": "thread.started", "thread_id": "codex-1"}).to_string(),
        json!({"type": "item.completed", "item": {"type": "agent_message", "text": answer}})
            .to_string(),
        json!({"type": "turn.completed", "usage": {}}).to_string(),
    ]
}

// State settings keep the section and scroll offset in the window.
// Locate controls there and scroll the actual page before pressing them.
fn agent_controls(app: &App) -> Vec<(cellix_render::Rect, crate::settings_page::Control)> {
    screen(app);
    app.route
        .window(|w| {
            w.settings
                .as_ref()
                .unwrap()
                .page
                .controls(w.settings_area().unwrap())
        })
        .unwrap_or_else(|| {
            app.settings_page
                .as_ref()
                .unwrap()
                .controls(app.sheet_area())
        })
}

fn show_integrations(app: &mut App) {
    use crate::settings_page::{Control, Section};
    app.run(Command::OpenSettings);
    let at = agent_controls(app)
        .into_iter()
        .find(|(_, c)| *c == Control::Section(Section::Integrations))
        .unwrap()
        .0;
    click(app, at.x + 1, at.y);
    screen(app);
}

fn scroll_agents(app: &mut App, rows: usize) {
    if let Some(area) = app.route.window(|w| w.settings_area().unwrap()) {
        for _ in 0..rows {
            let (x, y) = (area.x + 2, area.y + 2);
            app.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::ScrollDown,
                x,
                y,
                fine_x: x as f32,
                fine_y: y as f32 + 0.5,
                mods: Mods::default(),
            }));
        }
    } else {
        let area = app.sheet_area();
        app.settings_page
            .as_mut()
            .unwrap()
            .scroll_by(rows as isize, area);
    }
    screen(app);
}

pub(super) fn open_runner(app: &mut App, editing: Option<usize>) {
    if !app.route.enabled() {
        app.open_agent_form(editing);
        return;
    }
    use crate::settings_page::Control;
    if app.route.window(|w| w.settings.is_some()) != Some(true) {
        show_integrations(app);
    }
    scroll_agents(app, 50);
    let wanted = editing.map_or(Control::AddAgent, Control::EditAgent);
    let at = agent_controls(app)
        .into_iter()
        .find(|(_, c)| *c == wanted)
        .unwrap_or_else(|| panic!("missing {wanted:?} in {}", screen(app).text()))
        .0;
    click(app, at.x + 1, at.y);
}

/// The row of the screen that says `words`, and the column `then` starts at on it.
fn on_row_of(grid: &Grid, words: &str, then: &str) -> (u16, u16) {
    let (_, y) = find(grid, words);
    let row = grid.row_text(y);
    let at = row
        .find(then)
        .unwrap_or_else(|| panic!("no {then:?} beside {words:?}: {row}"));
    (row[..at].chars().count() as u16, y)
}

/// Settings › Integrations has a Default agent, Auto, Claude, Codex or Gemini, kept in the
/// `ask_agent` setting: a press on Codex keeps it, and every card under it still shows. Polish
/// then runs Codex, not Claude Code, read-only with nothing but its prompt, and says it's
/// Codex's; the doc is still read through Claude Code, whatever the Default agent is.
#[test]
fn the_default_agent_is_picked_in_settings_and_polish_runs_it() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    stand_in_for(dir.path(), "codex");
    app.run(Command::OpenSettings);
    let integrations = {
        let page = app.settings_page.as_ref().unwrap();
        let spots = page.controls(app.sheet_area());
        let section = crate::settings_page::Section::Integrations;
        let tab = spots
            .iter()
            .find(|(_, c)| *c == crate::settings_page::Control::Section(section));
        tab.unwrap().0
    };
    click(&mut app, integrations.x + 1, integrations.y);
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Default agent",
        "Answers Ask, Polish, Validate and Compass",
        "Auto",
        "Gemini",
    ] {
        assert!(text.contains(words), "{words:?} in\n{text}");
    }
    // Every card stands under it. (Which agents this machine has is the page's own look, so
    // the cards that depend on it are `settings_page`'s tests'.)
    for card in ["Claude Code", "Codex", "Gemini CLI", "Browser"] {
        assert!(text.contains(card), "{card:?} in\n{text}");
    }
    let (x, y) = on_row_of(&grid, "Default agent", "Codex");
    click(&mut app, x + 1, y);
    assert_eq!(app.settings.ask_agent.as_deref(), Some("codex"));
    assert_eq!(
        crate::settings::default_agent_name(app.settings.ask_agent.as_deref()),
        "codex"
    );
    app.run(Command::CloseTab);
    assert!(app.settings_page.is_none());

    // The doc is read through Claude Code still.
    read_doc(dir.path(), &mut app);
    assert_eq!(runs(dir.path()), 1);
    assert_eq!(runs_of(dir.path(), "codex"), 0);
    let long = "I think this is a problem because if one consumer gets slow for whatever reason \
                then all of the events behind it are going to wait.";
    comment(&mut app, "slow consumer", long);
    let short = "One slow consumer stalls its partition. How is that detected?";
    answers_for(dir.path(), "codex", 1, &codex_printed(short));
    press_on_card(&mut app, "Draft, not posted yet", "Polish");
    let text = shows(&mut app, "Use This").text();
    assert_eq!(runs_of(dir.path(), "codex"), 1, "Codex polished it");
    assert_eq!(runs(dir.path()), 1, "and Claude Code didn't");
    let (args, prompt, side) = given_for(dir.path(), "codex", 1);
    assert_eq!(side, "1", "a side run, which no hook takes for an agent's");
    assert_eq!(args.first().map(String::as_str), Some("exec"));
    assert_eq!(values(&args, "--sandbox"), ["read-only"]);
    assert!(prompt.contains("short, clear and kind"), "{prompt}");
    assert!(prompt.contains(long), "{prompt}");
    assert!(text.contains("Codex · 10 words, from 26"), "{text}");
    assert_eq!(thread_saying(&app, long).text, long);
}

/// Validate, on one of the reviewer's comments on a page of the project: the Default agent
/// runs with no tools, given the whole document, the words the comment is on and the comment,
/// and its one line shows under the comment, a verdict on a chip with the kind and who said it,
/// and why. The comment's words and kind stay as they were. What it said is kept with the
/// comment, so a new Cellix shows it, until the comment is edited.
#[test]
fn validate_says_whether_a_comment_holds_up_and_never_changes_it() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    let words = "Where is a slow consumer noticed?";
    comment(&mut app, "slow consumer", words);
    app.dock.open = true;
    app.dock.show_comments();
    answers(
        dir.path(),
        1,
        &printed(
            "**Already answered (Evidence):** Traffic and capacity says each partition is \
             drained by one consumer.",
        ),
    );
    press_on_card(&mut app, words, "Validate");
    let text = shows(&mut app, "Already answered").text();
    assert_eq!(runs(dir.path()), 1);
    let (args, prompt, side) = given(dir.path(), 1);
    assert_eq!(side, "1");
    assert_eq!(values(&args, "--tools"), [""], "no tools at all");
    assert!(
        args.contains(&"--strict-mcp-config".to_string()),
        "{args:?}"
    );
    assert!(values(&args, "--allowedTools").is_empty(), "{args:?}");
    assert!(prompt.contains(DOC), "the whole document: {prompt}");
    assert!(
        prompt.contains("The words the comment is on: slow consumer"),
        "{prompt}"
    );
    assert!(prompt.contains(words), "{prompt}");
    assert!(
        prompt.contains("Holds up, Doesn't hold, Already answered"),
        "{prompt}"
    );
    for said in [
        "Evidence · Claude Code",
        "drained by one consumer",
        "Dismiss",
    ] {
        assert!(text.contains(said), "{said:?} in\n{text}");
    }
    let thread = thread_saying(&app, words);
    assert_eq!(thread.text, words, "the comment is as it was");
    assert!(thread.kind.is_empty(), "its kind too");
    let validation = thread.validation.clone().expect("kept with the comment");
    assert_eq!(
        validation.verdict,
        cellix_review::threads::Verdict::AlreadyAnswered
    );
    assert_eq!(validation.kind, "Evidence");

    // A new Cellix shows it from the comments file.
    let mut again = App::new(dir.path().to_path_buf(), (210, 46));
    again.open(&path).unwrap();
    show_comments(&mut again);
    assert!(screen(&again).text().contains("Already answered"));
    assert_eq!(runs(dir.path()), 1, "nothing ran again");

    // Edited, the comment's words are new, and what was said of the old ones goes.
    press_on_card(&mut app, words, "Edit");
    typed(&mut app, " And who is told?");
    key(&mut app, Key::Enter);
    let text = screen(&app).text();
    assert!(text.contains("And who is told?"), "{text}");
    assert!(!text.contains("Already answered"), "{text}");
}

/// On a remote doc's draft, Validate is the same press, and posts nothing: what it said stands
/// under the draft, green where it holds up, beside Polish's words, both at once. It's kept
/// through a Sync and a new Cellix. Dismiss takes it away and leaves the draft and Polish's
/// words as they were.
#[test]
fn validate_on_a_draft_is_kept_through_sync_and_reopening_till_dismissed() {
    use cellix_render::Paint;
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let words = "How is a stalled partition noticed?";
    comment(&mut app, "slow consumer", words);
    answers(
        dir.path(),
        2,
        &printed("Holds up (Correctness): Nothing in the doc says how a stall is noticed."),
    );
    press_on_card(&mut app, "Draft, not posted yet", "Validate");
    let text = shows(&mut app, "Holds up").text();
    assert!(text.contains("Correctness · Claude Code"), "{text}");
    let (args, prompt, _) = given(dir.path(), 2);
    assert!(values(&args, "--allowedTools").is_empty(), "{args:?}");
    assert!(prompt.contains(DOC), "{prompt}");
    assert!(!prompt.contains("add this one comment"), "{prompt}");
    assert_eq!(state_of(&app, words), Some(Sent::Draft), "nothing posted");
    // Its chip in green, the colour a comment that holds up has.
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let green = app.view.theme.git_added;
    let chip = grid.paint.iter().any(
        |p| matches!(p, Paint::Text { text, color, .. } if text == "Holds up" && *color == green),
    );
    assert!(chip, "the verdict in green");
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));

    // Polish too: both stand at once.
    answers(
        dir.path(),
        3,
        &printed("How is a stalled partition noticed?"),
    );
    press_on_card(&mut app, "Draft, not posted yet", "Polish");
    let text = shows(&mut app, "Use This").text();
    assert!(text.contains("Holds up"), "{text}");

    // Sync, and a new Cellix: still there.
    answers(dir.path(), 4, &printed(&read_answer(json!([]))));
    let (x, y) = find(&screen(&app), "Sync");
    click(&mut app, x + 1, y);
    until(&mut app, "synced", |app| {
        runs(dir.path()) == 4 && app.remote.reading.is_none()
    });
    assert!(screen(&app).text().contains("Holds up"));
    app.keep_state().unwrap();
    let mut again = App::new(dir.path().to_path_buf(), (210, 46));
    again.restore_state();
    show_comments(&mut again);
    let text = screen(&again).text();
    assert!(text.contains("Holds up"), "{text}");
    assert!(text.contains("Use This"), "{text}");

    press_on_card(&mut app, "Holds up", "Dismiss");
    let text = screen(&app).text();
    assert!(!text.contains("Holds up"), "{text}");
    assert!(text.contains("Use This"), "Polish's words stay: {text}");
    let thread = thread_saying(&app, words);
    assert!(thread.validation.is_none());
    assert_eq!(state_of(&app, words), Some(Sent::Draft));
    assert_eq!(runs(dir.path()), 4);
}

/// The words of a card's buttons, in the order they stand, from the row under its words to the
/// card's end: what's on the screen's rows from `card` on, up to `till`.
fn buttons_after(grid: &Grid, card: &str, till: &str) -> String {
    let (_, top) = find(grid, card);
    let mut said = String::new();
    for y in top + 1..grid.height() {
        let row = grid.row_text(y);
        if row.contains(till) {
            break;
        }
        said.push_str(&row);
        said.push('\n');
    }
    said
}

/// Whether `words` stand in `said` in this order.
fn in_order(said: &str, words: &[&str]) -> bool {
    let mut from = 0;
    words.iter().all(|word| match said[from..].find(word) {
        Some(at) => {
            from += at + word.len();
            true
        }
        None => false,
    })
}

/// The reviewer's own card on a page of the project has one filled Send, then Reply and Resolve,
/// with Validate, Polish and Copy behind its "⋯" (to-do #66); a remote draft keeps Post to Doc,
/// Validate, Polish, Copy, Ask Agent and Reply, and someone else's Reply and Ask Agent. Polish
/// works on a page's comment as on a draft: Use This takes its words as Edit's Save does, so a
/// comment an agent was told of is an edited one, not told again; Copy copies its words.
#[test]
fn the_same_buttons_stand_on_both_and_polish_works_on_a_page() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    let words = "I wonder if one slow consumer could hold back everything behind it here?";
    comment(&mut app, "slow consumer", words);
    app.dock.open = true;
    app.dock.show_comments();
    let grid = screen(&app);
    let said = buttons_after(&grid, "I wonder if one", "\u{2003}");
    assert!(
        in_order(&said, &["Send to", "Reply", "Resolve"]) && !said.contains("Validate"),
        "{said}"
    );
    press_on_card(&mut app, words, "Copy");
    assert_eq!(app.view.outgoing_clipboard.as_deref(), Some(words));
    if !app.route.enabled() {
        assert_eq!(app.clipboard, words);
    }

    // Told to an agent, then polished and used: an edited comment, its words new.
    let id = thread_saying(&app, words).id;
    if let Some(thread) = app.threads.iter_mut().find(|t| t.id == id) {
        thread.told = Some(0);
    }
    let short = "Can one slow consumer hold back the rest?";
    answers(dir.path(), 1, &printed(short));
    press_on_card(&mut app, words, "Polish");
    let text = shows(&mut app, "Use This").text();
    assert!(text.contains("Claude Code · 8 words, from 13"), "{text}");
    let (args, prompt, _) = given(dir.path(), 1);
    assert_eq!(values(&args, "--tools"), [""]);
    assert!(prompt.contains(words), "{prompt}");
    assert_eq!(thread_saying(&app, words).text, words, "not till Use This");
    press_on_card(&mut app, "Polished", "Use This");
    let thread = thread_saying(&app, short);
    assert_eq!(thread.told, Some(0), "an edited comment, as Edit leaves it");
    assert!(thread.polished.is_none());
    assert!(thread.remote.is_none());
    assert!(!screen(&app).text().contains("Use This"));

    // A remote doc's draft, and someone else's comment, read the same way.
    app.settings.remote_docs_mcp = Some(SERVER.to_string());
    answers(dir.path(), 2, &printed(&read_answer(json!([]))));
    app.run(Command::ReviewRemoteDoc);
    typed(&mut app, LINK);
    key(&mut app, Key::Enter);
    shows(&mut app, "From team-docs, read by Claude Code");
    comment(&mut app, "holiday week", "Which week exactly?");
    let grid = screen(&app);
    let said = buttons_after(&grid, "Which week exactly?", "\u{2003}");
    assert!(
        in_order(
            &said,
            &[
                "Post to Doc",
                "Validate",
                "Polish",
                "Copy",
                "Ask Agent",
                "Reply"
            ]
        ),
        "{said}"
    );
    assert!(
        !said.contains("Resolve"),
        "a doc's comment is the doc's to resolve: {said}"
    );
    let said = buttons_after(&grid, "Where does 3x come from?", "You \u{b7}");
    assert!(
        in_order(&said, &["Reply", "Ask Agent", "Open in Doc"]),
        "{said}"
    );
    assert!(
        !said.contains("Validate") && !said.contains("Polish"),
        "{said}"
    );
    assert_eq!(runs(dir.path()), 2, "one polish, one read: nothing posted");
}

/// A stand-in `claude` that holds every run till a file named `go` is there, and keeps count
/// of how many ran at once, the most in `claude.most`. Each run answers `answer`.
pub(crate) fn holding_stand_in(dir: &Path, answer: &str) {
    let bin = dir.join("bin");
    let record = bin.join("claude");
    let live = bin.join("live");
    fs::create_dir_all(&live).unwrap();
    let out = bin.join("claude.held");
    fs::write(&out, printed(answer).join("\n") + "\n").unwrap();
    let script = format!(
        "#!/bin/sh\n\
         set -C; n=1; while ! (: > '{rec}.run.'$n) 2>/dev/null; do n=$((n + 1)); done; set +C\n\
         /bin/cat > '{rec}.prompt.'$n\n\
         : > '{live}/'$n\n\
         now=$(/bin/ls '{live}' | /usr/bin/wc -l | /usr/bin/tr -d ' ')\n\
         most=$(/bin/cat '{rec}.most' 2>/dev/null || echo 0)\n\
         if [ \"$now\" -gt \"$most\" ]; then echo $now > '{rec}.most'; fi\n\
         while [ ! -e '{go}' ]; do [ -d '{live}' ] || exit 1; /bin/sleep 0.05; done\n\
         /bin/rm -f '{live}/'$n\n\
         while IFS= read -r line; do printf '%s\\n' \"$line\"; done < '{out}'\n",
        rec = record.display(),
        live = live.display(),
        go = dir.join("go").display(),
        out = out.display(),
    );
    crate::test_program::write_program(&record, script).unwrap();
}

/// How many runs the holding stand-in has had: a file each, which the shell itself makes only
/// where there's none (`set -C`), as two runs at once would both read one count and write the
/// same next one. Not `mkdir`: Ubuntu 26.04's, from uutils, can tell two at once that each
/// made the same folder, and one run was then never counted.
pub(crate) fn held_runs(dir: &Path) -> usize {
    fs::read_dir(dir.join("bin"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("claude.run."))
        .count()
}

fn most_at_once(dir: &Path) -> usize {
    fs::read_to_string(dir.join("bin").join("claude.most"))
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

/// Validate All, at the top of the Comments pane, validates every comment of the reviewer's
/// that has nothing from Validate yet, two at a time, the pane's head saying "Validating 2 of
/// 5" with a Stop; Stop lets the two under way finish and starts none of the rest. Pressed
/// again it takes the rest, never more than two at once, and none twice.
#[test]
fn validate_all_runs_two_at_a_time_and_stop_cancels_the_rest() {
    let (dir, mut app) = project();
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    for (words, text) in [
        ("At launch", "Which launch?"),
        ("order events", "All of them?"),
        ("three times", "Three times what?"),
        ("holiday week", "Which week?"),
        ("slow consumer", "How slow?"),
    ] {
        comment(&mut app, words, text);
    }
    app.dock.open = true;
    app.dock.show_comments();
    holding_stand_in(dir.path(), "Holds up (Clarity): It's vague.");
    let (x, y) = find(&screen(&app), "Validate All");
    click(&mut app, x + 1, y);
    until(&mut app, "two started", |_| held_runs(dir.path()) == 2);
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(held_runs(dir.path()), 2, "two at a time");
    let text = screen(&app).text();
    assert!(text.contains("Validating 2 of 5"), "{text}");
    let (x, y) = find(&screen(&app), "Stop");
    click(&mut app, x + 1, y);
    fs::write(dir.path().join("go"), "").unwrap();
    until(&mut app, "the two finished", |app| {
        app.threads
            .iter()
            .filter(|t| t.validation.is_some())
            .count()
            == 2
    });
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(held_runs(dir.path()), 2, "Stop started none of the rest");
    let text = screen(&app).text();
    assert!(!text.contains("Validating"), "{text}");
    assert!(
        text.contains("Validate All"),
        "three still have none: {text}"
    );

    // Again: the three left, each once, never more than two at once.
    fs::remove_file(dir.path().join("go")).unwrap();
    let (x, y) = find(&screen(&app), "Validate All");
    click(&mut app, x + 1, y);
    until(&mut app, "two started again", |_| {
        held_runs(dir.path()) == 4
    });
    assert!(screen(&app).text().contains("Validating 2 of 3"));
    fs::write(dir.path().join("go"), "").unwrap();
    until(&mut app, "all validated", |app| {
        app.threads.iter().all(|t| t.validation.is_some())
    });
    assert_eq!(held_runs(dir.path()), 5, "none twice");
    assert_eq!(most_at_once(dir.path()), 2);
    let prompts: Vec<String> = (1..=5).map(|n| given(dir.path(), n).1).collect();
    for text in [
        "Which launch?",
        "All of them?",
        "Three times what?",
        "Which week?",
        "How slow?",
    ] {
        let told = prompts.iter().filter(|p| p.contains(text)).count();
        assert_eq!(told, 1, "{text:?} validated once");
    }
    assert!(
        !screen(&app).text().contains("Validate All"),
        "none left to validate"
    );
}

/// Post All Drafts asks first, saying how many, and posts nothing till Post is pressed; then
/// posts each draft once, one at a time, each card saying where it stands. One the doc tool
/// refuses says why on its card, and the rest still go.
#[test]
fn post_all_drafts_asks_first_and_posts_each_once_one_at_a_time() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let drafts = [
        ("slow consumer", "How slow is slow?"),
        ("holiday week", "Which week exactly?"),
        ("order events", "All the order events?"),
    ];
    for (words, text) in drafts {
        comment(&mut app, words, text);
    }
    let (x, y) = find(&screen(&app), "Post All Drafts");
    click(&mut app, x + 1, y);
    let text = screen(&app).text();
    assert!(text.contains("Post 3 comments to the doc?"), "{text}");
    assert_eq!(runs(dir.path()), 1, "nothing posted while it asks");
    let (x, y) = find(&screen(&app), "Cancel");
    click(&mut app, x + 1, y);
    for _ in 0..10 {
        app.poll();
    }
    assert_eq!(runs(dir.path()), 1, "Cancel posts nothing");

    answers(dir.path(), 2, &printed(r#"{"id": "c-1"}"#));
    answers(
        dir.path(),
        3,
        &printed(r#"{"error": "The doc is locked for comments."}"#),
    );
    answers(dir.path(), 4, &printed(r#"{"id": "c-3"}"#));
    let (x, y) = find(&screen(&app), "Post All Drafts");
    click(&mut app, x + 1, y);
    // The question's buttons, on the row under it that has Cancel.
    let grid = screen(&app);
    let (_, asked) = find(&grid, "Post 3 comments to the doc?");
    let y = (asked + 1..grid.height())
        .find(|y| grid.row_text(*y).contains("Cancel"))
        .expect("the question's buttons");
    let row = grid.row_text(y);
    let x = row[..row.find("Post").expect("its Post")].chars().count() as u16;
    if app.route.enabled() {
        std::thread::sleep(super::DIALOG_ARM);
    }
    click(&mut app, x + 1, y);
    // One at a time: never two posts under way, each card saying where it stands.
    let deadline = Instant::now() + PATIENCE;
    loop {
        assert!(app.remote.posts.len() <= 1, "one post at a time");
        let tried = drafts.iter().all(|(_, text)| {
            matches!(
                state_of(&app, text),
                Some(Sent::Posted { .. } | Sent::Failed { .. })
            )
        });
        if tried && app.remote.posts.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "never all tried");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(runs(dir.path()), 4, "each posted once");
    let prompts: Vec<String> = (2..=4).map(|run| given(dir.path(), run).1).collect();
    for (_, text) in drafts {
        let told = prompts.iter().filter(|p| p.contains(text)).count();
        assert_eq!(told, 1, "{text:?} posted once");
    }
    for prompt in &prompts {
        assert!(
            prompt.contains("Otherwise add only this comment, once"),
            "{prompt}"
        );
    }
    // The second post failed, and the third went all the same.
    let second = drafts
        .iter()
        .find(|(_, text)| prompts[1].contains(text))
        .map(|(_, text)| *text)
        .unwrap();
    for (_, text) in drafts {
        let state = state_of(&app, text);
        if text == second {
            assert!(matches!(state, Some(Sent::Failed { .. })), "{state:?}");
        } else {
            assert!(
                matches!(state, Some(Sent::Posted { .. })),
                "{text}: {state:?}"
            );
        }
    }
    let text = screen(&app).text();
    assert!(text.contains("locked"), "why on its card: {text}");
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(runs(dir.path()), 4);
}

/// The bulk row's buttons flow to another row where the pane's head has no room, as a
/// card's buttons do, each whole, never cut short; a press on one that flowed works as
/// one that fit would.
#[test]
fn bulk_buttons_flow_where_the_narrow_pane_has_no_room() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(
        home.join(".claude.json"),
        r#"{"mcpServers":{"team-docs":{"command":"docs-mcp"}}}"#,
    )
    .unwrap();
    stand_in(dir.path());
    let mut app = App::new(dir.path().to_path_buf(), (64, 40));
    app.side_path = Some(bin.into_os_string());
    app.remote.env = Some(HashMap::from([(
        "HOME".to_string(),
        home.display().to_string(),
    )]));
    // The doc read, as the read would leave it (the read's own wait can't run in a window
    // this narrow, whose strip has no room for its words): its files written, its pane open.
    let slug = "queue-launch";
    let folder = remote::folder(dir.path(), slug);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("doc.md"), DOC).unwrap();
    let doc_file = format!(".cellix/remote/{slug}/doc.md");
    app.remote.docs.insert(
        slug.to_string(),
        remote::Meta {
            title: "Queue service launch".to_string(),
            link: LINK.to_string(),
            version: "12".to_string(),
            server: SERVER.to_string(),
            synced: cellix_review::threads::now(),
            others: 0,
        },
    );
    // The drafts, made as the doc read's comments are: at 64 columns the doc page's words
    // can't be selected, so they're put in place of a comment made on them.
    let at = cellix_review::threads::now();
    for (n, (quote, text)) in [
        ("slow consumer", "How slow is slow?"),
        ("holiday week", "Which week exactly?"),
        ("order events", "All of them?"),
    ]
    .into_iter()
    .enumerate()
    {
        app.threads.push(cellix_review::Thread {
            id: 6 + n as u32,
            file: doc_file.clone(),
            line: 5,
            quote: quote.to_string(),
            text: text.to_string(),
            placed: true,
            at: at + n as u64,
            remote: Some(cellix_review::threads::Remote::draft()),
            ..Default::default()
        });
    }
    app.open(&dir.path().join(&doc_file)).unwrap();
    show_comments(&mut app);
    let text = screen(&app).text();
    assert!(text.contains("Validate All"), "{text}");
    assert!(text.contains("Polish All"), "{text}");
    assert!(
        text.contains("Post All Drafts"),
        "whole, never cut short: {text}"
    );
    // A press on one that flowed asks as the wide pane's does, and posts nothing till Post.
    let (x, y) = find(&screen(&app), "Post All Drafts");
    click(&mut app, x + 1, y);
    let text = screen(&app).text();
    assert!(text.contains("Post 3 comments to the doc?"), "{text}");
    assert_eq!(runs(dir.path()), 0, "nothing posted while it asks");
    let (x, y) = find(&screen(&app), "Cancel");
    click(&mut app, x + 1, y);
    for _ in 0..10 {
        app.poll();
    }
    assert_eq!(runs(dir.path()), 0, "Cancel posts nothing");
    for text in ["How slow is slow?", "Which week exactly?", "All of them?"] {
        assert!(matches!(state_of(&app, text), Some(Sent::Draft)), "{text}");
    }
}

/// A press on a kind's pill lists only that kind, and Validate All then takes only what's
/// listed: the pane's row acts on what the pane shows.
#[test]
fn validate_all_takes_only_the_kind_the_pill_lists() {
    let (dir, mut app) = project();
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    for (words, text) in [
        ("At launch", "Which launch?"),
        ("order events", "All of them?"),
        ("three times", "Three times what?"),
    ] {
        comment(&mut app, words, text);
    }
    app.threads[0].kind = "Clarity".into();
    app.threads[1].kind = "Evidence".into();
    app.threads[2].kind = "Clarity".into();
    app.dock.open = true;
    app.dock.show_comments();
    holding_stand_in(dir.path(), "Holds up (Clarity): It's vague.");
    let (x, y) = find(&screen(&app), "Clarity 2");
    click(&mut app, x + 1, y);
    let text = screen(&app).text();
    assert!(
        !text.contains("All of them?"),
        "the other kind isn't listed: {text}"
    );
    let (x, y) = find(&screen(&app), "Validate All");
    click(&mut app, x + 1, y);
    until(&mut app, "the two listed started", |_| {
        held_runs(dir.path()) == 2
    });
    fs::write(dir.path().join("go"), "").unwrap();
    until(&mut app, "both validated", |app| {
        app.threads
            .iter()
            .filter(|t| t.validation.is_some())
            .count()
            == 2
    });
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(held_runs(dir.path()), 2, "only the kind listed");
    let prompts: Vec<String> = (1..=2).map(|n| given(dir.path(), n).1).collect();
    for text in ["Which launch?", "Three times what?"] {
        let told = prompts.iter().filter(|p| p.contains(text)).count();
        assert_eq!(told, 1, "{text:?} told once");
    }
    assert!(
        !prompts.iter().any(|p| p.contains("All of them?")),
        "not the kind not listed: {prompts:?}"
    );
    let text = screen(&app).text();
    assert_eq!(text.matches("Holds up").count(), 2, "{text}");
}

/// A runner that works stands in the Default agent row after the built-ins, and a press
/// picks it for Ask, Polish and Validate: `ask_agent` keeps its name, as it keeps a
/// built-in's command.
#[test]
fn the_default_agent_row_offers_a_runner_and_keeps_its_name() {
    let (dir, mut app) = project();
    let script = "#!/bin/sh\nexec sleep 30\n";
    crate::test_program::write_program(&dir.path().join("bin/claude-ds"), script).unwrap();
    app.settings.agents.push(crate::settings::CustomAgent {
        name: "Claude (DeepSeek)".to_string(),
        command: "claude-ds".to_string(),
        like: "claude".to_string(),
    });
    app.run(Command::OpenSettings);
    let integrations = {
        let page = app.settings_page.as_ref().unwrap();
        let spots = page.controls(app.sheet_area());
        let section = crate::settings_page::Section::Integrations;
        let tab = spots
            .iter()
            .find(|(_, c)| *c == crate::settings_page::Control::Section(section));
        tab.unwrap().0
    };
    click(&mut app, integrations.x + 1, integrations.y);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("Claude (DeepSeek)"), "{text}");
    // A press on it picks it.
    let (x, y) = on_row_of(&grid, "Default agent", "Claude (DeepSeek)");
    click(&mut app, x + 1, y);
    assert_eq!(app.settings.ask_agent.as_deref(), Some("Claude (DeepSeek)"));
}

/// Settings › Integrations has a Your agents card: each of the person's runners with Edit
/// and Remove, each runner found on the PATH with Add as its agent, and Add Agent, which
/// opens a form. A press on Add as Claude Code adds the found runner; Edit opens the form
/// filled; Remove asks first and takes it out of every offer.
#[test]
fn the_your_agents_card_lists_adds_edits_and_removes_runners() {
    let (dir, mut app) = project();
    for name in ["claude-ds", "codex-fast"] {
        crate::test_program::write_program(
            &dir.path().join(format!("bin/{name}")),
            "#!/bin/sh\nexec sleep 30\n",
        )
        .unwrap();
    }
    app.settings.agents.push(crate::settings::CustomAgent {
        name: "Claude (DeepSeek)".to_string(),
        command: "claude-ds".to_string(),
        like: "claude".to_string(),
    });
    show_integrations(&mut app);
    // The card is below the agents' cards: the page scrolls whole, and its rows come into
    // view.
    scroll_agents(&mut app, 50);
    let grid = screen(&app);
    let text = grid.text();
    // The added runner, its command and what it works like; the found one, offered, added
    // by nothing yet.
    assert!(text.contains("Claude (DeepSeek)"), "{text}");
    assert!(text.contains("works like Claude Code"), "{text}");
    assert!(text.contains("claude-ds"), "{text}");
    assert!(text.contains("codex-fast"), "found, never added: {text}");
    assert_eq!(app.settings.agents.len(), 1, "nothing adds itself");
    // A press on Add as Codex adds it, as the agent its name's prefix says.
    let (x, y) = on_row_of(&grid, "codex-fast", "Add as Codex");
    click(&mut app, x + 1, y);
    assert_eq!(app.settings.agents.len(), 2);
    assert_eq!(app.settings.agents[1].command, "codex-fast");
    assert_eq!(app.settings.agents[1].like, "codex");
    // Edit opens the form filled with what it is.
    let grid = screen(&app);
    let (x, y) = on_row_of(&grid, "codex-fast", "Edit");
    click(&mut app, x + 1, y);
    let text = screen(&app).text();
    assert!(text.contains("Edit Agent"), "{text}");
    assert!(text.contains("codex-fast"), "{text}");
    key(&mut app, Key::Esc);
    // Remove asks first, and takes it out.
    let grid = screen(&app);
    let (x, y) = on_row_of(&grid, "codex-fast", "Remove");
    click(&mut app, x + 1, y);
    assert!(screen(&app).text().contains("Remove codex-fast?"));
    // The dialog's own Remove, on its buttons' row.
    let grid = screen(&app);
    let (_, asked) = find(&grid, "Remove codex-fast?");
    let buttons = (asked + 1..grid.height())
        .find(|y| grid.row_text(*y).contains("Cancel"))
        .expect("the dialog's buttons");
    let row = grid.row_text(buttons);
    let at = row.find("Remove").expect("the dialog's Remove");
    let x = row[..at].chars().count() as u16 + 1;
    app.dialog_stood();
    click(&mut app, x, buttons);
    assert_eq!(app.settings.agents.len(), 1);
    assert!(
        !app.settings
            .agents
            .iter()
            .any(|a| a.command == "codex-fast")
    );
}

/// The Add Agent dialog's Add answers a press where the button is: the whole row it stands
/// on, not only its upper half, and the runner it holds is kept.
#[test]
fn the_add_agent_dialogs_add_answers_a_press_on_the_button() {
    let (dir, mut app) = project();
    open_runner(&mut app, None);
    typed(&mut app, "DeepSeek");
    key(&mut app, Key::Tab);
    typed(&mut app, "claude-ds");
    let grid = screen(&app);
    let (_, y) = find(&grid, "Cancel");
    let (x, _) = find_from(&grid, "Add", y).expect("the Add button");
    // The middle of the button, as a person presses it.
    click(&mut app, x + 1, y);
    assert!(
        matches!(app.view.overlay, Overlay::None),
        "the dialog stayed:\n{}",
        screen(&app).text()
    );
    assert_eq!(app.settings.agents.len(), 1);
    assert_eq!(app.settings.agents[0].command, "claude-ds");
    let _ = dir;
}

/// On rows with air the dialog's parts and buttons are raised in their rows, as a card's are:
/// a press where the button is painted answers, in the band its paint stands in.
#[test]
fn the_add_agent_forms_raised_add_answers_where_it_is_painted() {
    let (dir, mut app) = project();
    app.set_measure(std::rc::Rc::new(
        cellix_render::FontMeasure::new(17, 50).with_type_row(36),
    ));
    open_runner(&mut app, None);
    typed(&mut app, "DeepSeek");
    key(&mut app, Key::Tab);
    typed(&mut app, "claude-ds");
    let grid = screen(&app);
    let (x, y) = find(&grid, "Add Agent");
    // The title is raised over its row, so its paint stands above it.
    let raised = grid.paint.iter().any(|p| match p {
        cellix_render::Paint::Text { y: at, .. } => *at < i32::from(y) * cellix_render::UNIT,
        _ => false,
    });
    assert!(raised, "the dialog's words are raised in their rows");
    let (_, buttons) = find(&grid, "Cancel");
    let (bx, _) = find_from(&grid, "Add", buttons).expect("the Add button");
    let _ = x;
    let (_, raise) = app.agent_form_layout().lifts();
    // Where it's painted: the button's middle, raised as its paint is.
    let press = |app: &mut App, fine_y: f32| {
        for kind in [MouseKind::Left, MouseKind::Up] {
            app.handle(Event::Mouse(MouseEvent {
                kind,
                x: bx + 1,
                y: buttons,
                fine_x: (bx + 1) as f32,
                fine_y,
                mods: Mods::default(),
            }));
        }
    };
    press(&mut app, buttons as f32 + 0.5 - raise);
    assert!(
        matches!(app.view.overlay, Overlay::None),
        "{}",
        screen(&app).text()
    );
    assert_eq!(app.settings.agents.len(), 1);
    let _ = dir;
}

/// The Add Agent dialog lists the agents a runner can work like as choices, two columns where
/// there's room: each with its name and its program, the picked one ringed. A press on one
/// picks it and Save keeps it; Cancel stands before Save, as the To-do dialog's does; the
/// command says when it's on the PATH; a narrow window lists them in one column.
#[test]
fn the_add_agent_dialog_lists_what_a_runner_works_like_and_picks_by_a_press() {
    let (dir, mut app) = project();
    crate::test_program::write_program(
        &dir.path().join("bin/claude-ds"),
        "#!/bin/sh\nexec sleep 30\n",
    )
    .unwrap();
    app.settings.agents.push(crate::settings::CustomAgent {
        name: "Claude Code (DeepSeek)".to_string(),
        command: "claude-ds".to_string(),
        like: "claude".to_string(),
    });
    open_runner(&mut app, Some(0));
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Edit Agent",
        "Works like",
        "Claude Code",
        "Cursor CLI",
        "cursor-agent",
        "Kiro CLI",
        "kiro-cli",
        "on PATH",
        "how a session resumes",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Two columns: Claude Code and Codex share a row, and seven take four rows.
    let (_, claude) = find(&grid, "Claude Code (DeepSeek)");
    let codex = (claude + 1..grid.height())
        .find(|y| grid.row_text(*y).contains("Codex"))
        .expect("Codex's row");
    assert!(
        grid.row_text(codex).contains("Claude Code") && grid.row_text(codex).contains("claude "),
        "Claude Code beside Codex:\n{text}"
    );
    let kiro = (codex..grid.height())
        .find(|y| grid.row_text(*y).contains("Kiro CLI"))
        .unwrap();
    assert_eq!(kiro, codex + 3, "{text}");
    // The picked one is ringed: its ring a filled dot on the cell tier, the rest hollow.
    let picked = grid.row_text(codex);
    assert!(picked.contains('●') && picked.contains('○'), "{picked}");
    // Cancel before Save, on one row.
    let (_, buttons) = find(&grid, "Cancel");
    let row = grid.row_text(buttons);
    assert!(
        row.find("Cancel").unwrap() < row.find("Save").unwrap(),
        "{row}"
    );
    // A press on Codex picks it, and Save keeps it.
    let row = grid.row_text(codex);
    let x = row
        .find("Codex")
        .map(|i| row[..i].chars().count() as u16)
        .unwrap();
    click(&mut app, x + 1, codex);
    let grid = screen(&app);
    let row = grid.row_text(codex);
    let codex_at = row.find("Codex").unwrap();
    let ring = row[..codex_at].rfind(['●', '○']).unwrap();
    assert!(row[ring..].starts_with('●'), "Codex is picked: {row}");
    let (bx, _) = find_from(&grid, "Save", buttons).expect("Save");
    click(&mut app, bx + 1, buttons);
    assert!(
        matches!(app.view.overlay, Overlay::None),
        "{}",
        screen(&app).text()
    );
    assert_eq!(app.settings.agents[0].like, "codex");

    // A narrow window: one column, every agent on a row of its own.
    app.handle(Event::Resize(60, 40));
    open_runner(&mut app, Some(0));
    let grid = screen(&app);
    let text = grid.text();
    let first = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("Gemini CLI"))
        .expect("Gemini CLI");
    assert!(!grid.row_text(first).contains("OpenCode"), "{text}");
    assert!(grid.row_text(first + 1).contains("OpenCode"), "{text}");
    assert!(text.contains("Cancel") && text.contains("Save"), "{text}");
}

/// Polish runs the Default agent: where that's one of the person's runners, the runner's own
/// command runs, with its like agent's treatment and its own name on the card; what the
/// command printed on failure reaches the card, as any agent's does.
#[test]
fn polish_runs_a_runner_as_the_default_agent() {
    let (dir, mut app) = project();
    // A stand-in runner that behaves as the stand-in claude does: each run answers what it's
    // told, and it records how it was run; the doc's read goes through the stand-in claude.
    stand_in(dir.path());
    stand_in_for(dir.path(), "claude-ds");
    app.settings.agents.push(crate::settings::CustomAgent {
        name: "Claude (DeepSeek)".to_string(),
        command: "claude-ds".to_string(),
        like: "claude".to_string(),
    });
    app.settings.ask_agent = Some("Claude (DeepSeek)".to_string());
    // The doc's read runs the runner too (it works like Claude Code): its first run answers
    // the read, its second the polish.
    answers_for(
        dir.path(),
        "claude-ds",
        1,
        &printed(&read_answer(json!([]))),
    );
    read_doc(dir.path(), &mut app);
    let long = "I think this is a problem because if one consumer gets slow for whatever reason \
                then all of the events behind it are going to wait.";
    comment(&mut app, "slow consumer", long);
    let short = "One slow consumer stalls its partition. How is that detected?";
    answers_for(dir.path(), "claude-ds", 2, &printed(short));
    press_on_card(&mut app, "Draft, not posted yet", "Polish");
    let text = shows(&mut app, "Use This").text();
    assert_eq!(
        runs_of(dir.path(), "claude-ds"),
        2,
        "the runner read and polished"
    );
    assert_eq!(runs(dir.path()), 0, "and plain claude didn't");
    let (_args, prompt, side) = given_for(dir.path(), "claude-ds", 2);
    assert_eq!(side, "1", "a side run, which no hook takes for an agent's");
    assert!(prompt.contains("short, clear and kind"), "{prompt}");
    assert!(
        text.contains("Claude (DeepSeek) · 10 words, from 26"),
        "the card says who: {text}"
    );
    // The doc is still read through Claude Code, not the runner, until the Default agent
    // names a runner that works like Claude Code.
    assert_eq!(thread_saying(&app, long).text, long);
}

/// Agents turned off are offered nowhere new: not the + menu, Review with…, New Worktree or
/// the Default agent row, which Auto answers for; what's already running keeps its tab and
/// can still be resumed; turned back on, they're offered again.
#[test]
fn agents_turned_off_are_offered_nowhere_new_and_back_when_on() {
    let (dir, mut app) = project();
    // Without a repository the form never opens and an absent choice proves nothing.
    assert!(
        std::process::Command::new("git")
            .current_dir(dir.path())
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success()
    );
    app.agents.pretend_installed(&["claude", "codex", "gemini"]);
    // A Codex session already running, as one going keeps its tab however the switch stands.
    stand_in(dir.path());
    app.agent_program = Some(dir.path().join("bin/claude").display().to_string());
    app.open_agent("codex");
    let sessions = app.dock.sessions.len();
    assert_eq!(sessions, 1);
    // Turn Codex and Gemini off, on the Your agents card's switches.
    show_integrations(&mut app);
    scroll_agents(&mut app, 20);
    let off = |app: &mut App, key: &str| {
        let spot = agent_controls(app)
            .into_iter()
            .find(|(_, c)| matches!(c, crate::settings_page::Control::ToggleAgent(k) if k == key))
            .map(|(rect, _)| rect)
            .unwrap_or_else(|| panic!("no switch for {key}"));
        click(app, spot.x + 1, spot.y);
    };
    off(&mut app, "codex");
    off(&mut app, "gemini");
    assert_eq!(
        app.settings.disabled_agents,
        vec!["codex".to_string(), "gemini".to_string()]
    );
    app.run(Command::CloseTab);
    // Offered nowhere new: not the + menu, Review with…, nor New Worktree's choice. (The
    // running Codex tab says "Codex" on the tab row; the menus' own rows are what's read.)
    let labels = |app: &App| match &app.view.overlay {
        super::Overlay::Menu(menu) => menu.labels(),
        _ => panic!("no menu"),
    };
    let plus = |app: &mut App| {
        let grid = screen(app);
        let (x, y) = if app.route.enabled() {
            app.route
                .window(|w| {
                    let area = w.layout().side?.tabs;
                    (area.x..area.right())
                        .find(|&x| {
                            w.hit(x, area.y)
                                == Some(cellix_components::state::window::Hit::StartProgram)
                        })
                        .map(|x| (x, area.y))
                })
                .flatten()
                .unwrap_or_else(|| panic!("no + on the side pane: {}", grid.text()))
        } else {
            let title = app.title_of(app.dock_area().unwrap());
            (app.dock.plus_x(title) + 1, title.y)
        };
        click(app, x, y);
        let menu = if app.route.enabled() {
            let grid = screen(app);
            app.route
                .window(|w| w.menu.as_ref().map(|m| m.labels()))
                .flatten()
                .unwrap_or_else(|| panic!("no + menu: {}", grid.text()))
        } else {
            labels(app)
        };
        assert!(menu.iter().any(|l| l == "Claude Code"), "{menu:?}");
        menu
    };
    let palette = |app: &mut App, enabled: bool| {
        for (command, offered) in [
            ("Open Claude Code", true),
            ("Open Codex", enabled),
            ("Open Gemini CLI", enabled),
        ] {
            app.run(Command::CommandPalette);
            typed(app, command);
            let shown = screen(app).text();
            assert_eq!(
                shown.contains(&format!("Agent: {command}")),
                offered,
                "{command}: {shown}"
            );
            key(app, Key::Esc);
        }
        assert_eq!(app.dock.sessions.len(), sessions);
    };
    palette(&mut app, false);
    let menu = plus(&mut app);
    assert!(
        !menu.iter().any(|l| l == "Codex" || l == "Gemini CLI"),
        "{menu:?}"
    );
    key(&mut app, Key::Esc);
    app.run(Command::ReviewWith);
    let menu = if app.route.enabled() {
        let grid = screen(&app);
        app.route
            .window(|w| w.menu.as_ref().map(|m| m.labels()))
            .flatten()
            .unwrap_or_else(|| panic!("no Review with menu: {}", grid.text()))
    } else {
        labels(&app)
    };
    assert!(menu.iter().any(|l| l == "Claude Code"), "{menu:?}");
    assert!(
        !menu.iter().any(|l| l == "Codex" || l == "Gemini CLI"),
        "{menu:?}"
    );
    key(&mut app, Key::Esc);
    app.run(Command::NewWorktree);
    let shown = screen(&app).text();
    let choices = shown
        .lines()
        .find(|line| line.contains("Start in it"))
        .unwrap_or_else(|| panic!("no worktree choices: {shown}"));
    assert!(
        choices.contains("Claude Code") && choices.contains("Nothing"),
        "{choices}"
    );
    assert!(
        !choices.contains("Codex") && !choices.contains("Gemini"),
        "{choices}"
    );
    assert!(
        !shown.contains("Gemini CLI") && !shown.contains("  Codex  "),
        "not a choice in New Worktree: {shown}"
    );
    key(&mut app, Key::Esc);
    // The running Codex tab is untouched, and it can still be resumed.
    assert_eq!(app.dock.sessions.len(), sessions);
    // The Default agent row offers neither, and Auto answers.
    show_integrations(&mut app);
    let has = |app: &App, name: &str| {
        agent_controls(app)
            .iter()
            .any(|(_, c)| matches!(c, crate::settings_page::Control::DefaultAgent(n) if *n == name))
    };
    assert!(has(&app, "auto") && has(&app, "claude"));
    assert!(
        !has(&app, "codex") && !has(&app, "gemini"),
        "turned off: not in the row"
    );
    // Turned back on, they're offered again.
    scroll_agents(&mut app, 20);
    off(&mut app, "codex");
    off(&mut app, "gemini");
    assert!(app.settings.disabled_agents.is_empty());
    app.run(Command::CloseTab);
    palette(&mut app, true);
    let menu = plus(&mut app);
    assert!(
        menu.iter().any(|l| l == "Codex") && menu.iter().any(|l| l == "Gemini CLI"),
        "{menu:?}"
    );
    key(&mut app, Key::Esc);
    app.run(Command::NewWorktree);
    // When all labels cannot fit, Tab steps through the compact selector.
    for expected in ["Claude Code", "Codex", "Gemini CLI", "Nothing"] {
        let shown = screen(&app).text();
        assert!(
            shown
                .lines()
                .any(|line| line.contains("Start in it") && line.contains(expected)),
            "{expected}: {shown}"
        );
        key(&mut app, Key::Tab);
    }
    key(&mut app, Key::Esc);
}

/// A remote doc's tab is a tab: closed, it stays closed after a restart, while its cached
/// review, drafts and comments stay for an intentional open with no read at all, and a remote
/// tab still open comes back beside the local tabs.
#[test]
fn a_closed_remote_tab_stays_closed_after_a_restart() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let root = dir.path().to_path_buf();
    // A local file beside it, and a second cached review opened and then closed.
    fs::write(root.join("notes.md"), "# Local\n\nWords.\n").unwrap();
    app.open(&root.join("notes.md")).unwrap();
    let second_read = remote::Fetched {
        title: "Second doc".to_string(),
        link: "https://docs.example/d/second".to_string(),
        version: "3".to_string(),
        markdown: "# Second doc\n\nAnother page.\n".to_string(),
        comments: Vec::new(),
    };
    let second_meta = remote::Meta {
        title: second_read.title.clone(),
        link: second_read.link.clone(),
        version: second_read.version.clone(),
        server: SERVER.to_string(),
        synced: 1_795_500_000,
        others: 0,
    };
    let second = remote::slug(&second_read.link);
    remote::write(&root, &second, &second_read, &second_meta).unwrap();
    app.load_remote_docs();
    open_cached(&mut app, &second);
    assert!(screen(&app).text().contains("Second doc"));
    // An unposted draft on that doc, whose tab is then closed.
    comment(&mut app, "Another page", "Check the wording.");
    let kept = thread_saying(&app, "Check the wording.").clone();
    assert_eq!(state_of(&app, "Check the wording."), Some(Sent::Draft));
    let closed = root.join(remote::doc_file(&second));
    let at = app
        .editors
        .iter()
        .position(|editor| editor.buffer.path() == Some(closed.as_path()))
        .expect("the second doc's tab");
    app.set_active(at);
    app.run(Command::CloseTab);
    assert!(
        !screen(&app).text().contains("Second doc"),
        "its tab closes"
    );
    assert_eq!(
        app.editors.len(),
        2,
        "the other doc and the local file stay"
    );

    app.keep_state().unwrap();
    drop(app);
    let mut again = App::new(root.clone(), (210, 46));
    again.side_path = Some(root.join("bin").into_os_string());
    again.remote.env = Some(HashMap::from([(
        "HOME".to_string(),
        root.join("home").display().to_string(),
    )]));
    again.restore_state();
    let paths: Vec<std::path::PathBuf> = again
        .editors
        .iter()
        .filter_map(|editor| editor.buffer.path().map(Path::to_path_buf))
        .collect();
    let first = root.join(remote::doc_file(&remote::slug(LINK)));
    assert!(
        paths.contains(&root.join("notes.md")),
        "the local file is back: {paths:?}"
    );
    assert!(
        paths.contains(&first),
        "the remote doc still open is back: {paths:?}"
    );
    assert!(
        !paths.contains(&closed),
        "the closed remote doc stays closed: {paths:?}"
    );
    assert!(
        again.remote.docs.contains_key(&second),
        "its cached review is kept"
    );
    // Its unposted draft is still there, with its words and state.
    let draft = thread_saying(&again, "Check the wording.");
    assert_eq!(draft.text, kept.text);
    assert_eq!(draft.file, kept.file);
    assert_eq!(state_of(&again, "Check the wording."), Some(Sent::Draft));
    // Deliberately submitting its link opens the cached review and syncs it, as before; the
    // unposted draft survives the sync.
    let before = runs(dir.path());
    let synced = json!({
        "title": "Second doc",
        "link": second_read.link,
        "version": 4,
        "markdown": "# Second doc\n\nAnother page.\n",
        "comments": [],
    })
    .to_string();
    answers(dir.path(), before + 1, &printed(&synced));
    again.run(Command::ReviewRemoteDoc);
    typed(&mut again, &second_read.link);
    key(&mut again, Key::Enter);
    until(&mut again, "synced", |app| app.remote.reading.is_none());
    assert_eq!(runs(dir.path()), before + 1, "the deliberate link syncs");
    assert_eq!(state_of(&again, "Check the wording."), Some(Sent::Draft));
    let reopened = thread_saying(&again, "Check the wording.");
    assert_eq!(reopened.text, kept.text);
    assert_eq!(reopened.file, kept.file);
    let text = screen(&again).text();
    assert!(text.contains("Second doc"), "{text}");
    assert!(text.contains("Check the wording."), "{text}");
    assert!(text.contains("Draft, not posted yet"), "{text}");

    // An empty workspace of tabs keeps every cached review closed, and End Review is still
    // the only thing that takes the cache away.
    while !again.editors.is_empty() {
        again.run(Command::CloseTab);
    }
    assert!(again.editors.is_empty(), "no tabs at all");
    again.keep_state().unwrap();
    drop(again);
    let mut third = App::new(root.clone(), (210, 46));
    third.restore_state();
    assert!(
        third.editors.is_empty(),
        "an empty workspace reopens nothing"
    );
    assert!(
        third.remote.docs.contains_key(&second),
        "the cache is still there to open on purpose"
    );
}

/// A project whose `claude` is a deterministic shared-document fixture: it reads and posts
/// against `$HOME/shared-doc.json`, and writes each prompt it was given under
/// `$HOME/shared-doc-prompts`. The fixture stands for the agent and the doc tool's read and
/// write tools together, so a test sees exactly what Cellix asked and what the doc then holds.
fn provider_project(state: serde_json::Value) -> (TempDir, App) {
    let (dir, app) = project();
    // The side run's PATH is its bin folder alone, so python is named by its path.
    let script = include_str!("../../tests/fixtures/shared_doc.py").replacen(
        "#!/usr/bin/env python3",
        "#!/usr/bin/python3",
        1,
    );
    let bin = dir.path().join("bin").join("claude");
    crate::test_program::write_program(&bin, script).unwrap();
    let folder = dir.path().join(".shared-doc");
    fs::create_dir_all(folder.join("prompts")).unwrap();
    fs::write(folder.join("state.json"), state.to_string()).unwrap();
    fs::write(folder.join("mode"), "").unwrap();
    (dir, app)
}

fn provider_state(dir: &Path) -> serde_json::Value {
    let text = fs::read_to_string(dir.join(".shared-doc").join("state.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn set_provider_state(dir: &Path, state: &serde_json::Value) {
    fs::write(
        dir.join(".shared-doc").join("state.json"),
        state.to_string(),
    )
    .unwrap();
}

fn provider_prompts(dir: &Path) -> Vec<String> {
    let folder = dir.join(".shared-doc").join("prompts");
    let mut found: Vec<(usize, String)> = fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let n = name.strip_suffix(".txt")?.parse().ok()?;
                    Some((n, fs::read_to_string(entry.path()).ok()?))
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, text)| text).collect()
}

fn select_nth(app: &mut App, words: &str, n: usize) {
    let editor = app.editor_mut().unwrap();
    let text = editor.buffer.text();
    let start = text
        .match_indices(words)
        .nth(n)
        .unwrap_or_else(|| panic!("{words:?} copy {n}"))
        .0;
    let start = text[..start].chars().count();
    select_range(app, start, start + words.chars().count());
}

fn provider_read(_dir: &Path, app: &mut App) {
    app.settings.remote_docs_mcp = Some(SERVER.to_string());
    app.run(Command::ReviewRemoteDoc);
    typed(app, LINK);
    key(app, Key::Enter);
    shows(app, "From team-docs, read by Claude Code");
}

fn provider_doc(version: u64, markdown: &str) -> serde_json::Value {
    json!({
        "title": "Shared methods",
        "link": LINK,
        "version": version,
        "markdown": markdown,
        "comments": [],
        "next": 0,
    })
}

/// A sentence written twice keeps its comment on the copy it was made on: the prompt names
/// the copy and the version, the fixture places it there, and the app keeps the doc's id.
#[test]
fn a_comment_on_the_second_copy_is_placed_on_that_copy() {
    let markdown = "# Shared methods\n\nThe study sampled 24 plots after the recount.\n\nSome \
                    words between.\n\nThe study sampled 24 plots after the recount.\n";
    let (dir, mut app) = provider_project(provider_doc(12, markdown));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 1);
    app.run(Command::AddComment);
    typed(&mut app, "Which count is this?");
    key(&mut app, Key::Enter);
    press_on_card(&mut app, "Which count is this?", "Post to Doc");
    until(&mut app, "posted", |app| {
        matches!(
            state_of(app, "Which count is this?"),
            Some(Sent::Posted { .. })
        )
    });
    let prompts = provider_prompts(dir.path());
    assert_eq!(prompts.len(), 2, "a read and a post");
    let post = &prompts[1];
    assert!(
        post.contains("They are on copy 2 of them"),
        "the second copy named: {post}"
    );
    assert!(
        post.contains("Read at version 12:"),
        "the version read: {post}"
    );
    let state = provider_state(dir.path());
    let comments = state["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0]["copy"], 2, "placed on the second copy");
    let thread = thread_saying(&app, "Which count is this?");
    assert_eq!(thread.remote.as_ref().unwrap().id, comments[0]["id"]);
}

/// The document moving under a comment is said, not posted somewhere else: the read version
/// is in the prompt, the fixture answers that it moved, and the draft stays with its words.
#[test]
fn a_document_that_moved_answers_rather_than_placing_the_comment() {
    let markdown = "# Shared methods\n\nThe study sampled 24 plots after the recount.\n";
    let (dir, mut app) = provider_project(provider_doc(12, markdown));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 0);
    app.run(Command::AddComment);
    typed(&mut app, "Where did the count go?");
    key(&mut app, Key::Enter);
    // The doc is version 13 now, and the words moved.
    let mut state = provider_state(dir.path());
    state["version"] = json!(13);
    state["moved"] = json!(true);
    set_provider_state(dir.path(), &state);
    press_on_card(&mut app, "Where did the count go?", "Post to Doc");
    until(&mut app, "failed", |app| {
        matches!(
            state_of(app, "Where did the count go?"),
            Some(Sent::Failed { .. })
        )
    });
    let state = provider_state(dir.path());
    assert!(
        state["comments"].as_array().unwrap().is_empty(),
        "nothing was added"
    );
    let thread = thread_saying(&app, "Where did the count go?");
    assert_eq!(thread.text, "Where did the count go?", "the draft stays");
    let said = screen(&app).text();
    assert!(said.contains("version 13"), "{said}");
    assert!(said.contains("no longer where they were"), "{said}");
}

/// A post whose answer was lost may have reached the doc: Retry asks the agent to look first,
/// the fixture finds the same comment and answers with its id, and the doc holds it once.
#[test]
fn a_retry_after_a_lost_answer_adds_no_second_comment() {
    let markdown = "# Shared methods\n\nThe study sampled 24 plots after the recount.\n";
    let (dir, mut app) = provider_project(provider_doc(12, markdown));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 0);
    app.run(Command::AddComment);
    typed(&mut app, "Check this count.");
    key(&mut app, Key::Enter);
    // The post reaches the doc and its answer is lost.
    fs::write(dir.path().join(".shared-doc").join("mode"), "lose").unwrap();
    press_on_card(&mut app, "Check this count.", "Post to Doc");
    until(&mut app, "failed", |app| {
        matches!(
            state_of(app, "Check this count."),
            Some(Sent::Failed { .. })
        )
    });
    let state = provider_state(dir.path());
    assert_eq!(
        state["comments"].as_array().unwrap().len(),
        1,
        "it reached the doc"
    );
    // The retry finds it before adding: one comment, posted.
    fs::write(dir.path().join(".shared-doc").join("mode"), "").unwrap();
    press_beside(&mut app, "Check this count.", "Copy", "Retry");
    until(&mut app, "posted", |app| {
        matches!(
            state_of(app, "Check this count."),
            Some(Sent::Posted { .. })
        )
    });
    let state = provider_state(dir.path());
    let comments = state["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1, "no second comment");
    let prompts = provider_prompts(dir.path());
    let retry = prompts.last().unwrap();
    assert!(
        retry.contains("check whether this same comment, by the person you're working for, is"),
        "{retry}"
    );
    let thread = thread_saying(&app, "Check this count.");
    assert_eq!(thread.remote.as_ref().unwrap().id, comments[0]["id"]);
}

/// A reply whose answer was lost may have reached the doc: Retry checks for the person's own
/// reply first, the fixture finds it, and Priya's comment holds it once.
#[test]
fn a_reply_retry_after_a_lost_answer_adds_no_second_reply() {
    let markdown = "# Shared methods\n\nThe study sampled 24 plots after the recount.\n";
    let mut state = provider_doc(12, markdown);
    state["comments"] = json!([{
        "id": "p1", "author": "Priya", "quote": "sampled 24 plots",
        "text": "Check this count.", "at": "2026-11-24T09:30:00Z",
        "resolved": false, "replies": [],
    }]);
    let (dir, mut app) = provider_project(state);
    provider_read(dir.path(), &mut app);
    press_beside(&mut app, "Check this count.", "Ask Agent", "Reply");
    typed(&mut app, "Counted twice, yes.");
    key(&mut app, Key::Enter);
    // The reply reaches the doc and its answer is lost.
    fs::write(dir.path().join(".shared-doc").join("mode"), "lose").unwrap();
    press_on_card(&mut app, "Counted twice, yes.", "Post Reply");
    until(&mut app, "failed", |app| {
        thread_saying(app, "Check this count.")
            .replies
            .iter()
            .any(|r| {
                r.text == "Counted twice, yes."
                    && matches!(
                        r.remote.as_ref().map(|r| &r.state),
                        Some(Sent::Failed { .. })
                    )
            })
    });
    let state = provider_state(dir.path());
    assert_eq!(
        state["comments"][0]["replies"].as_array().unwrap().len(),
        1,
        "it reached the doc"
    );
    // The retry finds it before adding: one reply, posted.
    fs::write(dir.path().join(".shared-doc").join("mode"), "").unwrap();
    press_beside(&mut app, "Counted twice, yes.", "Copy", "Retry");
    until(&mut app, "posted", |app| {
        thread_saying(app, "Check this count.")
            .replies
            .iter()
            .any(|r| {
                r.text == "Counted twice, yes."
                    && matches!(
                        r.remote.as_ref().map(|r| &r.state),
                        Some(Sent::Posted { .. })
                    )
            })
    });
    let state = provider_state(dir.path());
    let replies = state["comments"][0]["replies"].as_array().unwrap();
    assert_eq!(replies.len(), 1, "no second reply");
    let prompt = provider_prompts(dir.path()).last().unwrap().clone();
    assert!(
        prompt.contains("check whether this same reply, by the person you're working for, is"),
        "{prompt}"
    );
    let ours = thread_saying(&app, "Check this count.")
        .replies
        .iter()
        .find(|r| r.text == "Counted twice, yes.")
        .unwrap();
    assert_eq!(ours.remote.as_ref().unwrap().id, replies[0]["id"]);
}

/// The document with two like passages, each with words of its own around it.
const TWO_PASSAGES: &str = "# Shared methods\n\nIntro A.\n\nThe study sampled 24 plots after \
                            the recount.\n\nIntro B.\n\nThe study sampled 24 plots after the \
                            recount.\n";

fn sync_doc(dir: &Path, app: &mut App) {
    let before = provider_prompts(dir).len();
    let (x, y) = find(&screen(app), "Sync");
    click(app, x + 1, y);
    until(app, "synced", |app| {
        app.remote.reading.is_none() && provider_prompts(dir).len() > before
    });
}

/// A passage inserted above the comment's own moves its ordinal but not its words: after a
/// Sync, the post is reattached by the words around it, on the copy it means.
#[test]
fn a_like_passage_inserted_above_keeps_the_comment_on_its_passage() {
    let (dir, mut app) = provider_project(provider_doc(12, TWO_PASSAGES));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 1);
    app.run(Command::AddComment);
    typed(&mut app, "Which count is this?");
    key(&mut app, Key::Enter);
    // Version 13 puts another like passage ahead of both, so the comment's is copy three.
    let inserted = "# Shared methods\n\nIntro X.\n\nThe study sampled 24 plots after the \
                    recount.\n\nIntro A.\n\nThe study sampled 24 plots after the recount.\n\n\
                    Intro B.\n\nThe study sampled 24 plots after the recount.\n";
    let mut state = provider_state(dir.path());
    state["version"] = json!(13);
    state["markdown"] = json!(inserted);
    set_provider_state(dir.path(), &state);
    sync_doc(dir.path(), &mut app);
    press_on_card(&mut app, "Which count is this?", "Post to Doc");
    until(&mut app, "posted", |app| {
        matches!(
            state_of(app, "Which count is this?"),
            Some(Sent::Posted { .. })
        )
    });
    let prompts = provider_prompts(dir.path());
    let post = prompts.last().unwrap();
    assert!(post.contains("They are on copy 3 of them"), "{post}");
    let state = provider_state(dir.path());
    let comments = state["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0]["copy"], 3, "the passage it was made on");
}

/// When the document changed and the comment's own passage was removed, leaving a like one,
/// the post stops: nothing is added to the other passage, and the draft stays with why.
#[test]
fn a_passage_removed_under_a_comment_refuses_rather_than_moving_it() {
    let (dir, mut app) = provider_project(provider_doc(12, TWO_PASSAGES));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 1);
    app.run(Command::AddComment);
    typed(&mut app, "Where did this go?");
    key(&mut app, Key::Enter);
    let removed = "# Shared methods\n\nIntro A.\n\nThe study sampled 24 plots after the \
                   recount.\n";
    let mut state = provider_state(dir.path());
    state["version"] = json!(13);
    state["markdown"] = json!(removed);
    set_provider_state(dir.path(), &state);
    sync_doc(dir.path(), &mut app);
    press_on_card(&mut app, "Where did this go?", "Post to Doc");
    until(&mut app, "refused", |app| {
        matches!(
            state_of(app, "Where did this go?"),
            Some(Sent::Failed { .. })
        )
    });
    let state = provider_state(dir.path());
    assert!(
        state["comments"].as_array().unwrap().is_empty(),
        "nothing added to the like passage"
    );
    let thread = thread_saying(&app, "Where did this go?");
    assert_eq!(thread.text, "Where did this go?", "the draft stays");
    // The warning can wrap between "be" and "told" with the state pane's width.
    let grid = screen(&app);
    let (x, y) = find(&grid, "Couldn't post it:");
    let notice = (y..grid.height())
        .take(5)
        .map(|row| {
            let text: String = grid.row_text(row).chars().skip(x as usize).collect();
            text.trim().to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ");
    assert!(notice.contains("can't be told apart"), "{}", grid.text());
}

/// When the changed document holds two copies the words around the comment fit equally, the
/// post stops rather than guessing one: the draft stays and says why.
#[test]
fn a_change_that_leaves_two_like_copies_refuses_the_guess() {
    let (dir, mut app) = provider_project(provider_doc(12, TWO_PASSAGES));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 1);
    app.run(Command::AddComment);
    typed(&mut app, "Which count is this?");
    key(&mut app, Key::Enter);
    // Version 13 has two passages preceded by the same words as the comment's was.
    let doubled = "# Shared methods\n\nIntro A.\n\nThe study sampled 24 plots after the \
                   recount.\n\nIntro B.\n\nThe study sampled 24 plots after the recount.\
                   \n\nIntro B.\n\nThe study sampled 24 plots after the recount.\n";
    let mut state = provider_state(dir.path());
    state["version"] = json!(13);
    state["markdown"] = json!(doubled);
    set_provider_state(dir.path(), &state);
    sync_doc(dir.path(), &mut app);
    press_on_card(&mut app, "Which count is this?", "Post to Doc");
    until(&mut app, "refused", |app| {
        matches!(
            state_of(app, "Which count is this?"),
            Some(Sent::Failed { .. })
        )
    });
    let state = provider_state(dir.path());
    assert!(
        state["comments"].as_array().unwrap().is_empty(),
        "neither copy guessed"
    );
    let thread = thread_saying(&app, "Which count is this?");
    assert_eq!(thread.text, "Which count is this?", "the draft stays");
    // The warning can wrap between "be" and "told" with the state pane's width.
    let grid = screen(&app);
    let (x, y) = find(&grid, "Couldn't post it:");
    let notice = (y..grid.height())
        .take(5)
        .map(|row| {
            let text: String = grid.row_text(row).chars().skip(x as usize).collect();
            text.trim().to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ");
    assert!(notice.contains("can't be told apart"), "{}", grid.text());
}

/// Words gone from the document after a Sync keep the draft and say so, rather than post a
/// comment on nothing.
#[test]
fn words_gone_after_a_sync_keep_the_draft_and_say_so() {
    let (dir, mut app) = provider_project(provider_doc(12, TWO_PASSAGES));
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 0);
    app.run(Command::AddComment);
    typed(&mut app, "Which count is this?");
    key(&mut app, Key::Enter);
    let mut state = provider_state(dir.path());
    state["version"] = json!(13);
    state["markdown"] = json!("# Shared methods\n\nThe plots were counted.\n");
    set_provider_state(dir.path(), &state);
    sync_doc(dir.path(), &mut app);
    press_on_card(&mut app, "Which count is this?", "Post to Doc");
    until(&mut app, "refused", |app| {
        matches!(
            state_of(app, "Which count is this?"),
            Some(Sent::Failed { .. })
        )
    });
    let comments = provider_state(dir.path())["comments"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(comments, 0, "nothing added");
    let thread = thread_saying(&app, "Which count is this?");
    assert_eq!(thread.text, "Which count is this?", "the draft stays");
    assert!(
        screen(&app).text().contains("no longer in the document"),
        "{}",
        screen(&app).text()
    );
}

/// A retry's check is for the person's own comment: someone else's identical words are not
/// taken for it, and the person's comment is added once.
#[test]
fn a_post_is_not_taken_for_another_authors_same_words() {
    let markdown = "# Shared methods\n\nThe study sampled 24 plots after the recount.\n";
    let mut state = provider_doc(12, markdown);
    state["comments"] = json!([{
        "id": "p1", "author": "Priya", "quote": "sampled 24 plots",
        "text": "Check this count.", "at": "2026-11-24T09:30:00Z",
        "resolved": false, "replies": [],
    }]);
    let (dir, mut app) = provider_project(state);
    provider_read(dir.path(), &mut app);
    select_nth(&mut app, "sampled 24 plots", 0);
    app.run(Command::AddComment);
    typed(&mut app, "Check this count.");
    key(&mut app, Key::Enter);
    press_on_card(&mut app, "Draft, not posted yet", "Post to Doc");
    until(&mut app, "posted", |app| {
        matches!(
            ours_state(app, "Check this count."),
            Some(Sent::Posted { .. })
        )
    });
    let comments = provider_state(dir.path())["comments"]
        .as_array()
        .cloned()
        .unwrap();
    assert_eq!(comments.len(), 2, "Priya's and the person's");
    let mine = comments
        .iter()
        .find(|comment| comment["author"] == "You")
        .expect("the person's comment");
    let thread = ours(&app, "Check this count.");
    assert_eq!(thread.remote.as_ref().unwrap().id, mine["id"]);
}

/// The row of buttons under the reply that says `reply`: the first row under it that has
/// `last` on it, as its words.
fn reply_buttons(app: &App, reply: &str, last: &str) -> String {
    let grid = screen(app);
    let (_, top) = find(&grid, reply);
    (top + 1..grid.height())
        .map(|y| grid.row_text(y))
        .find(|row| row.contains(last))
        .unwrap_or_else(|| panic!("no {last:?} under {reply:?}:\n{}", grid.text()))
}

/// The reviewer's own reply on a page of the project has Validate and Polish as the comment
/// has, in the same row of buttons under its words. Polish is told the comment it answers and
/// the replies before it and keeps the reply's stance; Use This replaces that reply's words,
/// as Edit's Save does, and nothing else; Validate is told the thread and says its piece in a
/// box under the reply. An agent's reply has neither.
#[test]
fn a_reply_on_a_page_has_validate_and_polish_and_use_this_replaces_its_words() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    let words = "Where is a slow consumer noticed?";
    comment(&mut app, "slow consumer", words);
    let id = thread_saying(&app, words).id;
    if let Some(thread) = app.threads.iter_mut().find(|t| t.id == id) {
        thread.replies.push(cellix_review::threads::Reply::new(
            "Claude",
            "It isn't, today.",
        ));
    }
    app.dock.open = true;
    app.dock.show_comments();
    press_beside(&mut app, words, "Send to", "Reply");
    let long = "Then I think the doc should say how a slow one is found, because otherwise we \
                only learn of it from the people waiting.";
    typed(&mut app, long);
    key(&mut app, Key::Enter);

    let said = reply_buttons(&app, "Then I think the doc", "Polish");
    assert!(in_order(&said, &["Validate", "Polish"]), "{said}");
    // The agent's own reply has no buttons of its own: the next row of any is the comment's.
    let grid = screen(&app);
    let (_, theirs) = find(&grid, "It isn't, today.");
    let (_, mine) = find(&grid, "Then I think the doc");
    let (_, buttons) = find_from(&grid, "Polish", theirs).unwrap();
    assert!(
        buttons > mine,
        "the first Polish under the agent's reply is mine"
    );

    // Polish runs with the thread in its prompt, and says nothing to the doc or the comment.
    let short = "The doc should say how a slow consumer is found; today we hear from the waiting.";
    answers(dir.path(), 1, &printed(short));
    press_beside(&mut app, "Then I think the doc", "Validate", "Polish");
    let text = shows(&mut app, "Use This").text();
    let (args, prompt, _) = given(dir.path(), 1);
    assert_eq!(values(&args, "--tools"), [""]);
    assert!(prompt.contains("reply in a review thread"), "{prompt}");
    assert!(prompt.contains(&format!("Comment: {words}")), "{prompt}");
    assert!(prompt.contains("Claude: It isn't, today."), "{prompt}");
    assert!(prompt.contains("change only its words"), "{prompt}");
    assert!(prompt.contains(long), "{prompt}");
    assert!(text.contains("Polished"), "{text}");
    let thread = thread_saying(&app, words);
    assert_eq!(thread.replies[1].text, long, "not till Use This");
    assert!(thread.polished.is_none(), "the comment has none");

    // Use This changes that reply's words and nothing else.
    press_on_card(&mut app, "Polished", "Use This");
    let thread = thread_saying(&app, words);
    assert_eq!(thread.text, words);
    assert_eq!(thread.replies[0].text, "It isn't, today.");
    assert_eq!(thread.replies[1].text, short);
    assert!(thread.replies[1].polished.is_none());
    assert!(!screen(&app).text().contains("Use This"));

    // Validate is told the thread, and its answer stands under the reply, not the comment.
    answers(
        dir.path(),
        2,
        &printed("Holds up (Clarity): the doc has no way to find a slow consumer."),
    );
    press_beside(&mut app, "The doc should say how", "Validate", "Validate");
    let text = shows(&mut app, "Holds up").text();
    let (_, prompt, _) = given(dir.path(), 2);
    assert!(prompt.contains(DOC), "the whole document: {prompt}");
    assert!(prompt.contains("Claude: It isn't, today."), "{prompt}");
    assert!(prompt.contains("Check its claims"), "{prompt}");
    assert!(text.contains("Dismiss"), "{text}");
    let thread = thread_saying(&app, words);
    assert!(thread.validation.is_none());
    assert!(thread.replies[1].validation.is_some());
    press_on_card(&mut app, "Holds up", "Dismiss");
    assert!(thread_saying(&app, words).replies[1].validation.is_none());
    assert_eq!(runs(dir.path()), 2);
}

/// On a remote doc, the reviewer's reply to someone else's comment is a draft with Post Reply,
/// Validate, Polish and Copy, in that order, and Use This keeps it a draft with new words,
/// posting nothing. Once it's posted the doc has it and can't take new words, so only Validate
/// stands, and the card says why Polish doesn't. Sam's reply has neither.
#[test]
fn a_reply_to_a_remote_comment_has_both_while_a_draft_and_validate_alone_once_posted() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    press_beside(&mut app, "Where does 3x come from?", "Ask Agent", "Reply");
    let long = "I think the number should be linked, because the doc says three times and I \
                can't tell which week it is meant for.";
    typed(&mut app, long);
    key(&mut app, Key::Enter);
    let said = reply_buttons(&app, "I think the number", "Copy");
    assert!(
        in_order(&said, &["Post Reply", "Validate", "Polish", "Copy"]),
        "{said}"
    );
    let theirs = reply_buttons(&app, "Last year's growth", "Ask Agent");
    assert!(
        !theirs.contains("Polish") && !theirs.contains("Validate"),
        "{theirs}"
    );

    let short = "Can we link the number? Which week is it for?";
    answers(dir.path(), 2, &printed(short));
    press_beside(&mut app, "I think the number", "Post Reply", "Polish");
    shows(&mut app, "Use This");
    let (args, prompt, _) = given(dir.path(), 2);
    assert_eq!(values(&args, "--tools"), [""]);
    assert!(
        prompt.contains("Comment: Where does 3x come from?"),
        "{prompt}"
    );
    assert!(
        prompt.contains("Sam: Last year's growth on the same week."),
        "{prompt}"
    );
    assert!(prompt.contains(long), "{prompt}");
    press_on_card(&mut app, "Polished", "Use This");
    let thread = thread_saying(&app, "Where does 3x come from?");
    let mine = thread.replies.iter().find(|r| r.author == "You").unwrap();
    assert_eq!(mine.text, short);
    assert_eq!(mine.remote, Some(Remote::draft()), "still a draft");
    assert_eq!(runs(dir.path()), 2, "nothing posted");

    // Posted, it's the doc's: Validate stays and Polish goes, with the reason beside it.
    answers(dir.path(), 3, &printed(r#"{"id": "r-9"}"#));
    press_on_card(&mut app, short, "Post Reply");
    until(&mut app, "posted the reply", |app| {
        thread_saying(app, "Where does 3x come from?")
            .replies
            .iter()
            .any(|r| {
                r.text == short
                    && matches!(
                        r.remote.as_ref().map(|r| &r.state),
                        Some(Sent::Posted { .. })
                    )
            })
    });
    let said = reply_buttons(&app, short, "Validate");
    assert!(!said.contains("Polish"), "{said}");
    let grid = screen(&app);
    assert!(
        grid.text().contains("a posted reply is the doc's"),
        "{}",
        grid.text()
    );
    answers(
        dir.path(),
        4,
        &printed("Holds up (Clarity): it asks for one thing."),
    );
    press_beside(&mut app, short, "Validate", "Validate");
    shows(&mut app, "Dismiss");
    let (_, prompt, _) = given(dir.path(), 4);
    assert!(
        prompt.contains("Sam: Last year's growth on the same week."),
        "{prompt}"
    );
    assert_eq!(runs(dir.path()), 4);
}

fn ctrl_z(app: &mut App) {
    app.handle(Event::Key(KeyEvent::ctrl('z')));
}

/// Presses the Undo in the Comments pane's top row.
fn press_undo(app: &mut App) {
    let grid = screen(app);
    let (x, y) = find(&grid, "Undo");
    click(app, x + 1, y);
}

/// Press Delete in the question for the intended card, away from the buttons behind it.
fn confirm_comment_delete(app: &mut App, text: &str) {
    confirm_delete(app, thread_saying(app, text).id, None);
}

fn confirm_delete(app: &mut App, id: u32, reply: Option<usize>) {
    let words = "Delete";
    let grid = screen(app);
    let title = if app.route.enabled() {
        std::thread::sleep(super::DIALOG_ARM);
        match reply {
            Some(n) => format!("Delete reply {} on #{id}?", n + 1),
            None => format!("Delete comment #{id}?"),
        }
    } else if reply.is_some() {
        "Delete this reply?".to_owned()
    } else {
        "Delete this comment?".to_owned()
    };
    let (_, top) = find(&grid, &title);
    let y = (top + 1..grid.height())
        .find(|y| {
            let row = grid.row_text(*y);
            row.contains(words) && row.contains("Cancel")
        })
        .unwrap_or_else(|| panic!("no {words:?} in the dialog:\n{}", grid.text()));
    let row = grid.row_text(y);
    let at = row.find(words).unwrap();
    click(app, row[..at].chars().count() as u16 + 1, y);
}

/// A comment action that loses something can be undone, on a page of the project: the pane's
/// top row and the status bar say what happened and offer Undo, a press on it or Ctrl+Z puts
/// the comment back exactly as it was, and two actions undo newest first. Covered: dismissing
/// a suggestion, Resolve, Delete and Polish's Use This. The document's own undo isn't asked.
#[test]
fn comment_actions_can_be_undone_by_press_and_by_ctrl_z_newest_first() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    let first = "Where is a slow consumer noticed?";
    let second = "Which week exactly?";
    comment(&mut app, "slow consumer", first);
    comment(&mut app, "holiday week", second);
    app.dock.open = true;
    app.dock.show_comments();
    let before = app.threads.clone();
    let doc_before = app.editor_mut().unwrap().buffer.text();

    // Resolve, then undone by a press on Undo.
    press_on_card(&mut app, first, "Resolve");
    assert!(thread_saying(&app, first).resolved);
    let text = screen(&app).text();
    assert!(text.contains("Comment resolved (Ctrl+Z)"), "{text}");
    assert!(app.message.borrow().contains("Undo (Ctrl+Z)"));
    press_undo(&mut app);
    assert_eq!(app.threads, before, "exactly as it was");

    // Two Resolves undo newest first, by Ctrl+Z.
    press_on_card(&mut app, first, "Resolve");
    press_on_card(&mut app, second, "Resolve");
    ctrl_z(&mut app);
    assert!(!thread_saying(&app, second).resolved);
    assert!(thread_saying(&app, first).resolved, "the older one stays");
    ctrl_z(&mut app);
    assert_eq!(app.threads, before);

    // Delete asks first, then can be undone: its order and words are as they were.
    press_on_card(&mut app, first, "Delete");
    confirm_comment_delete(&mut app, first);
    assert!(app.threads.iter().all(|t| t.text != first));
    assert!(screen(&app).text().contains("Comment deleted"));
    ctrl_z(&mut app);
    assert_eq!(app.threads, before, "back in its place");

    // Use This replaces the words; undone, they and the suggestion are back.
    let short = "Where is a slow one found?";
    answers(dir.path(), 1, &printed(short));
    press_on_card(&mut app, first, "Polish");
    shows(&mut app, "Use This");
    let polished = app.threads.clone();
    press_on_card(&mut app, "Polished", "Use This");
    assert_eq!(thread_saying(&app, short).text, short);
    press_on_card(&mut app, second, "Resolve");
    ctrl_z(&mut app);
    assert!(!thread_saying(&app, second).resolved);
    ctrl_z(&mut app);
    assert_eq!(app.threads, polished, "words and Polish's words are back");

    // A suggestion dismissed by mistake.
    let fields = r#""id":90,"file":"plan.md","line":3,"text":"Add a paragraph on shedding","quote":"slow consumer","suggested_by":"Claude""#;
    app.threads
        .push(serde_json::from_str(&format!("{{{fields}}}")).unwrap());
    press_on_card(&mut app, "Add a paragraph on shedding", "Dismiss");
    assert!(thread_saying(&app, "Add a paragraph on shedding").resolved);
    assert!(
        screen(&app)
            .text()
            .contains("Suggestion dismissed (Ctrl+Z)")
    );
    press_undo(&mut app);
    let back = thread_saying(&app, "Add a paragraph on shedding");
    assert!(!back.resolved, "back, as a suggestion");
    assert_eq!(back.suggested_by, "Claude");
    assert_eq!(app.threads.len(), 3);

    // The document's own text and undo were never touched.
    assert_eq!(app.editor_mut().unwrap().buffer.text(), doc_before);
    assert_eq!(runs(dir.path()), 1);
}

/// Once a key or a press goes to the document, Ctrl+Z is the document's again.
#[test]
fn ctrl_z_is_the_documents_once_the_document_has_the_keyboard() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    let words = "Where is a slow consumer noticed?";
    comment(&mut app, "slow consumer", words);
    app.dock.open = true;
    app.dock.show_comments();
    press_on_card(&mut app, words, "Resolve");
    assert!(thread_saying(&app, words).resolved);
    // A key into the document.
    key(&mut app, Key::Down);
    ctrl_z(&mut app);
    assert!(
        thread_saying(&app, words).resolved,
        "the comment's undo isn't taken"
    );
}

/// On a remote doc the same: Use This on a draft, Validate's Dismiss and Delete on a draft are
/// each undone in reverse order, by Ctrl+Z and by the press. Nothing here reaches the doc's
/// service, so the stand-in is run only for Polish and Validate, never to undo.
#[test]
fn comment_actions_on_a_remote_doc_can_be_undone_and_reach_nothing_remote() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let long = "I think the number should be linked, because the doc says three times and I \
                can't tell which week it is meant for.";
    comment(&mut app, "holiday week", long);
    let drafted = app.threads.clone();

    // Polish, then Use This.
    let short = "Can we link the number?";
    answers(dir.path(), 2, &printed(short));
    press_on_card(&mut app, "Draft, not posted yet", "Polish");
    shows(&mut app, "Use This");
    let polished = app.threads.clone();
    press_on_card(&mut app, "Polished", "Use This");
    assert_eq!(state_of(&app, short), Some(Sent::Draft));
    assert!(screen(&app).text().contains("Comment words replaced"));

    // Validate, then Dismiss what it said.
    answers(
        dir.path(),
        3,
        &printed("Holds up (Clarity): nothing says which week."),
    );
    press_on_card(&mut app, short, "Validate");
    shows(&mut app, "Holds up");
    let validated = app.threads.clone();
    press_on_card(&mut app, "Holds up", "Dismiss");
    assert!(thread_saying(&app, short).validation.is_none());

    // Delete the draft: asked first.
    press_on_card(&mut app, short, "Delete");
    confirm_comment_delete(&mut app, short);
    assert!(app.threads.iter().all(|t| t.text != short));

    // Newest first: the delete, then the dismissal, then Use This.
    press_undo(&mut app);
    assert_eq!(app.threads, {
        let mut kept = validated.clone();
        for t in kept.iter_mut().filter(|t| t.text == short) {
            t.validation = None;
        }
        kept
    });
    ctrl_z(&mut app);
    assert_eq!(app.threads, validated, "what Validate said is back");
    ctrl_z(&mut app);
    assert_eq!(app.threads, polished, "the draft's own words are back");
    assert_eq!(
        state_of(&app, long),
        Some(Sent::Draft),
        "still a draft, never posted"
    );
    assert_ne!(app.threads, drafted, "Polish's words are still offered");
    assert_eq!(runs(dir.path()), 3, "nothing but Polish and Validate ran");
}

/// An agent's answer to the comment saying `text`, as `cellix reply` brings it.
fn answered(app: &mut App, text: &str, answer: &str) {
    let id = thread_saying(app, text).id;
    let (found, was_found) = std::sync::mpsc::channel();
    app.serve(cellix_agent::Request::Reply {
        id,
        author: "Claude Code".into(),
        text: answer.into(),
        found,
    });
    assert!(was_found.recv().unwrap(), "no comment for {answer:?}");
}

/// The comment's words changed to `to` by its card's Edit and Enter.
fn reworded(app: &mut App, text: &str, to: &str) {
    let id = thread_saying(app, text).id;
    if app.route.enabled() {
        show_comments(app);
        press_on_card(app, text, "Edit");
    } else {
        app.thread_hit(crate::threads::Hit::Edit(id));
    }
    app.handle(Event::Key(KeyEvent::ctrl('a')));
    typed(app, to);
    key(app, Key::Enter);
    assert_eq!(thread_saying(app, to).id, id);
}

/// What each reply on the comment saying `text` says, its words and its replies the same in the
/// file as on its card.
fn replies_on(dir: &Path, app: &App, text: &str) -> Vec<String> {
    let kept = cellix_review::threads::load(dir).unwrap();
    let on = thread_saying(app, text);
    let in_file = kept.iter().find(|t| t.id == on.id).expect("in the file");
    assert_eq!((&in_file.text, &in_file.replies), (&on.text, &on.replies));
    on.replies.iter().map(|r| r.text.clone()).collect()
}

/// A project's page with a comment on it saying `text`, its Comments pane open.
fn commented(text: &str) -> (TempDir, App) {
    let (dir, mut app) = project();
    let path = dir.path().join("plan.md");
    fs::write(&path, DOC).unwrap();
    app.open(&path).unwrap();
    comment(&mut app, "slow consumer", text);
    show_comments(&mut app);
    (dir, app)
}

const ASKED: &str = "Where is a slow consumer noticed?";

/// Undo takes back what an action did to a comment, and an answer that came after it stays, in
/// its place, on the card and in the file: after an Edit, a Resolve, and two undos in a row.
/// It put the whole comment back as it was, and the answer was gone for good (#326).
#[test]
fn undoing_a_comment_action_keeps_the_answers_that_came_since() {
    let (dir, mut app) = commented(ASKED);
    let dir = dir.path();
    answered(&mut app, ASKED, "In the lag chart.");
    let changed = "Who notices a slow consumer?";
    reworded(&mut app, ASKED, changed);
    answered(&mut app, changed, "Whoever is on call.");
    press_undo(&mut app);
    let both = ["In the lag chart.", "Whoever is on call."];
    assert_eq!(replies_on(dir, &app, ASKED), both);

    // Two in a row, with an answer after each.
    reworded(&mut app, ASKED, changed);
    answered(&mut app, changed, "An alert, too.");
    press_on_card(&mut app, changed, "Resolve");
    answered(&mut app, changed, "Added to the plan.");
    let all = [both[0], both[1], "An alert, too.", "Added to the plan."];
    ctrl_z(&mut app);
    assert!(!thread_saying(&app, changed).resolved);
    assert_eq!(replies_on(dir, &app, changed), all);
    ctrl_z(&mut app);
    assert_eq!(replies_on(dir, &app, ASKED), all);
}

/// A deleted reply comes back where it was, before the answers that came since, and an agent
/// isn't told again of what it had, nor left out of what it hadn't.
#[test]
fn undoing_a_deleted_reply_keeps_the_answers_that_came_since() {
    for told in [0, 1, 2] {
        let (dir, mut app) = commented(ASKED);
        let dir = dir.path();
        answered(&mut app, ASKED, "First.");
        answered(&mut app, ASKED, "Second.");
        app.threads[0].told = Some(told);
        let id = app.threads[0].id;
        if app.route.enabled() {
            point_at_words(&mut app, "First.");
            let (x, y) = find(&screen(&app), "Delete");
            click(&mut app, x + 1, y);
            confirm_delete(&mut app, id, Some(0));
        } else {
            app.thread_hit(crate::threads::Hit::DeleteReply(id, 0));
            app.press_button("Delete");
        }
        assert_eq!(replies_on(dir, &app, ASKED), ["Second."]);
        answered(&mut app, ASKED, "Third.");
        ctrl_z(&mut app);
        assert_eq!(
            replies_on(dir, &app, ASKED),
            ["First.", "Second.", "Third."]
        );
        assert_eq!(app.threads[0].told, Some(told));
    }
}

/// A comment made after another was deleted isn't given its number, so undoing the delete
/// brings that one back beside it: it took the new one's place, and the new one was gone.
#[test]
fn undoing_a_deleted_comment_keeps_the_comment_made_since() {
    let (dir, mut app) = commented(ASKED);
    let id = app.threads[0].id;
    delete_card(&mut app, id);
    assert!(app.threads.is_empty());
    let new = "Which week exactly?";
    comment(&mut app, "holiday week", new);
    app.dock.show_comments();
    answered(&mut app, new, "The first of December.");
    app.undo_comment();
    assert_eq!(thread_saying(&app, ASKED).id, id);
    assert_ne!(thread_saying(&app, new).id, id);
    assert_eq!(
        replies_on(dir.path(), &app, new),
        ["The first of December."]
    );
}

/// Whether a comment is resolved, once said by someone else since, isn't turned back: by its
/// doc as a Sync reads it, or with its plan as that's approved. The status says why.
#[test]
fn undo_leaves_what_someone_else_resolved_or_reopened_since() {
    let (dir, mut app) = commented(ASKED);
    let id = app.threads[0].id;
    let said = |app: &App| app.message.borrow().to_string();
    press_on_card(&mut app, ASKED, "Resolve");
    app.threads[0].resolved = false;
    ctrl_z(&mut app);
    assert!(!app.threads[0].resolved);
    assert!(
        said(&app).ends_with("not undone, as it was reopened since"),
        "{}",
        said(&app)
    );

    // Approved with its plan, it stays settled.
    press_on_card(&mut app, ASKED, "Resolve");
    app.settle_plan_threads(&dir.path().join("plan.md"), None, &[id]);
    ctrl_z(&mut app);
    assert!(app.threads[0].resolved);
    assert!(
        said(&app).ends_with("not undone, as it was resolved since"),
        "{}",
        said(&app)
    );

    // Resolved here and then in its doc, it stays as the doc has it.
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let theirs = "Where does 3x come from?";
    let id = thread_saying(&app, theirs).id;
    app.thread_hit(crate::threads::Hit::Resolve(id));
    let mut read: serde_json::Value = serde_json::from_str(&read_answer(json!([]))).unwrap();
    read["comments"][0]["resolved"] = json!(true);
    answers(dir.path(), 2, &printed(&read.to_string()));
    let (x, y) = find(&screen(&app), "Sync");
    click(&mut app, x + 1, y);
    until(&mut app, "synced", |app| {
        runs(dir.path()) == 2 && app.remote.reading.is_none()
    });
    app.undo_comment();
    assert!(thread_saying(&app, theirs).resolved);
    assert!(
        said(&app).ends_with("not undone, as it was resolved since"),
        "{}",
        said(&app)
    );
}

/// A remote draft posted with its new words keeps them, as its doc has them now.
#[test]
fn undo_leaves_the_words_a_doc_has_since() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    comment(&mut app, "holiday week", ASKED);
    let changed = "Which week exactly?";
    reworded(&mut app, ASKED, changed);
    let at = app.threads.iter().position(|t| t.text == changed).unwrap();
    app.threads[at].remote = Some(Remote::posted("c-41", 7));
    app.undo_comment();
    let on = thread_saying(&app, changed);
    assert_eq!(on.remote, Some(Remote::posted("c-41", 7)));
    let said = app.message.borrow().to_string();
    assert!(
        said.ends_with("not undone, as it was posted since"),
        "{said}"
    );
}

/// A comment on code waits among the review's notes. Undo changes the note back while it
/// waits; one that went to an agent since isn't put there again, and the status says so.
#[test]
fn undo_doesnt_tell_an_agent_twice_of_a_comment_it_took() {
    let (dir, mut app) = project();
    let path = dir.path().join("queue.rs");
    fs::write(&path, "fn drain() {}\nfn fill() {}\n").unwrap();
    app.open(&path).unwrap();
    comment(&mut app, "drain", ASKED);
    comment(&mut app, "fill", "And this one?");
    let waiting = |app: &App| -> Vec<String> {
        let notes = app.comments.lock().unwrap();
        notes.iter().map(|c| c.text.clone()).collect()
    };
    let both = [ASKED, "And this one?"];
    assert_eq!(waiting(&app), both);
    let changed = "Who drains it?";
    reworded(&mut app, ASKED, changed);
    assert_eq!(waiting(&app), [changed, both[1]]);
    app.undo_comment();
    assert_eq!(waiting(&app), both, "its words, in its place");

    // Resolved it doesn't wait; undone it does, in its place, once.
    let id = thread_saying(&app, ASKED).id;
    app.thread_hit(crate::threads::Hit::Resolve(id));
    assert_eq!(waiting(&app), [both[1]]);
    app.undo_comment();
    assert_eq!(waiting(&app), both);

    // Taken with its new words, it has gone.
    reworded(&mut app, ASKED, changed);
    app.comments.lock().unwrap().clear();
    app.undo_comment();
    assert!(waiting(&app).is_empty(), "{:?}", waiting(&app));
    thread_saying(&app, ASKED);
    let said = app.message.borrow().to_string();
    assert!(
        said.contains("an agent has it as it was before the undo"),
        "{said}"
    );
}

/// What waits for an agent: each note's line and words.
fn notes(app: &App) -> Vec<(usize, String)> {
    let waiting = app.comments.lock().unwrap();
    waiting.iter().map(|c| (c.line, c.text.clone())).collect()
}

/// A comment saying `text` on line `line` of the code in front.
fn on_line(app: &mut App, line: usize, text: &str) -> u32 {
    let editor = app.editor_mut().unwrap();
    let all = editor.buffer.text();
    let from: usize = all
        .lines()
        .take(line - 1)
        .map(|l| l.chars().count() + 1)
        .sum();
    select_range(app, from, from + "retry();".len());
    app.run(Command::AddComment);
    typed(app, text);
    key(app, Key::Enter);
    app.threads.last().unwrap().id
}

/// The same line of code three times, with "B" said of the first and "A" of the second.
fn alike() -> (TempDir, App, u32, u32) {
    let (dir, mut app) = project();
    let path = dir.path().join("queue.rs");
    fs::write(&path, "retry();\nfill();\nretry();\ndrain();\nretry();\n").unwrap();
    app.open(&path).unwrap();
    let first = on_line(&mut app, 1, "B");
    let second = on_line(&mut app, 3, "A");
    assert_eq!(notes(&app), [(1, "B".into()), (3, "A".into())]);
    (dir, app, first, second)
}

// Several notes can quote and say the same words. Use the displayed
// number to reach the intended card, including after a restart.
fn numbered_card(app: &mut App, id: u32, action: &str) {
    show_comments(app);
    press_on_card(app, &format!("#{id}"), action);
}

fn delete_card(app: &mut App, id: u32) {
    if app.route.enabled() {
        numbered_card(app, id, "Delete");
        confirm_delete(app, id, None);
    } else {
        app.thread_hit(crate::threads::Hit::Delete(id));
        app.press_button("Delete");
    }
}

fn edited(app: &mut App, id: u32, to: &str) {
    if app.route.enabled() {
        numbered_card(app, id, "Edit");
    } else {
        app.thread_hit(crate::threads::Hit::Edit(id));
    }
    app.handle(Event::Key(KeyEvent::ctrl('a')));
    typed(app, to);
    key(app, Key::Enter);
}

/// Two notes on the same words of a file that come to say the same are still two: Edit,
/// Resolve, Delete and Undo each change the one of their own comment, and one made after an
/// agent took them isn't changed for one it took (codex-review).
#[test]
fn each_comments_note_is_its_own_though_another_says_the_same() {
    let both = |a: &str, b: &str| vec![(1, a.to_string()), (3, b.to_string())];
    let (_dir, mut app, first, second) = alike();
    edited(&mut app, second, "B");
    assert_eq!(notes(&app), both("B", "B"));
    app.undo_comment();
    assert_eq!(notes(&app), both("B", "A"));

    edited(&mut app, second, "B");
    for delete in [false, true] {
        if delete {
            delete_card(&mut app, second);
        } else {
            app.thread_hit(crate::threads::Hit::Resolve(second));
        }
        assert_eq!(notes(&app), [(1, "B".to_string())], "deleted: {delete}");
        app.undo_comment();
        assert_eq!(notes(&app), both("B", "B"), "deleted: {delete}");
    }

    // An agent takes both, and a new comment there says the same.
    app.comments.lock().unwrap().clear();
    on_line(&mut app, 5, "B");
    app.undo_comment();
    assert_eq!(
        notes(&app),
        [(5, "B".to_string())],
        "the new one is as it was"
    );
    assert_eq!(
        app.threads.iter().find(|t| t.id == second).unwrap().text,
        "A"
    );
    assert_eq!(
        app.threads.iter().find(|t| t.id == first).unwrap().text,
        "B"
    );
}

/// An agent takes the notes just as a comment is resolved: the action took nothing out, so
/// Undo puts nothing back for the agent to be told twice (codex-review).
#[test]
fn a_note_an_agent_takes_during_an_action_doesnt_come_back() {
    let (_dir, mut app, _, second) = alike();
    app.undoable("Comment resolved", &[second], |app| {
        app.comments.lock().unwrap().clear();
        let thread = app.threads.iter_mut().find(|t| t.id == second).unwrap();
        thread.resolved = true;
        app.take_note_out(second);
    });
    app.undo_comment();
    assert!(!app.threads.iter().any(|t| t.resolved));
    assert_eq!(notes(&app), []);
}

/// The notes the last run kept, as Cellix 0.41 wrote them: with nothing of whose they are.
fn as_0_41_kept(kept: &str) -> String {
    let mut old: Vec<serde_json::Value> = serde_json::from_str(kept).unwrap();
    for note in &mut old {
        for new in ["thread", "made"] {
            assert!(note.as_object_mut().unwrap().remove(new).is_some());
        }
        assert_eq!(
            note.as_object().unwrap().len(),
            5,
            "what 0.41 wrote: {note}"
        );
    }
    serde_json::to_string(&old).unwrap()
}

/// The project opened again, with these notes kept from the last run.
fn reopened(dir: &TempDir, kept: &str) -> App {
    let mut app = App::new(dir.path().to_path_buf(), (210, 46));
    fs::write(app.unsent_file(), kept).unwrap();
    app.restore_unsent();
    app
}

/// Notes kept for the next run say which comment they're for; one an older Cellix kept, which
/// doesn't, is found by its words where one comment alone has them. What an agent is given
/// says nothing of it.
#[test]
fn notes_kept_for_the_next_run_find_their_comments() {
    use super::ThreadHit;
    let (dir, app, _, second) = alike();
    app.finish().unwrap();
    let kept = fs::read_to_string(app.unsent_file()).unwrap();
    for kept in [kept.clone(), as_0_41_kept(&kept)] {
        let mut next = reopened(&dir, &kept);
        let (reply, given) = std::sync::mpsc::channel();
        next.serve(cellix_agent::Request::Waiting(reply));
        assert!(!given.recv().unwrap().contains("thread"));
        next.thread_hit(ThreadHit::Resolve(second));
        assert_eq!(notes(&next), [(1, "B".to_string())]);
        next.undo_comment();
        next.finish().unwrap();
    }

    // Once both say the same, only the number tells whose each is.
    let mut app = reopened(&dir, &kept);
    edited(&mut app, second, "B");
    app.finish().unwrap();
    let kept = fs::read_to_string(app.unsent_file()).unwrap();
    let both = [(1, "B".to_string()), (3, "B".to_string())];
    for (kept, left) in [(kept.clone(), &both[..1]), (as_0_41_kept(&kept), &both[..])] {
        let mut next = reopened(&dir, &kept);
        next.thread_hit(ThreadHit::Resolve(second));
        assert_eq!(notes(&next), left);
        next.undo_comment();
        next.finish().unwrap();
    }
}

/// A comment that moved with its text is still its note's after a restart, though the note says
/// the line it was made on (codex-review).
#[test]
fn a_moved_comments_note_is_still_its_own_after_a_restart() {
    let (dir, mut app, _, second) = alike();
    let thread = app.threads.iter_mut().find(|t| t.id == second).unwrap();
    thread.line = 5;
    app.save_threads();
    app.finish().unwrap();
    let kept = fs::read_to_string(app.unsent_file()).unwrap();
    let mut next = reopened(&dir, &kept);
    edited(&mut next, second, "New words");
    let said: Vec<String> = notes(&next).into_iter().map(|(_, text)| text).collect();
    assert_eq!(said, ["B", "New words"]);
}

/// A note tied to no comment stays so: with one of the two it could be of deleted, the other
/// isn't taken for its own at the next start (codex-review).
#[test]
fn a_note_tied_to_none_stays_so_when_one_comment_alike_is_left() {
    use super::ThreadHit;
    let (dir, mut app, first, second) = alike();
    edited(&mut app, second, "B");
    app.finish().unwrap();
    let kept = fs::read_to_string(app.unsent_file()).unwrap();
    let mut next = reopened(&dir, &as_0_41_kept(&kept));
    delete_card(&mut next, first);
    next.finish().unwrap();
    let kept = fs::read_to_string(next.unsent_file()).unwrap();
    let mut last = reopened(&dir, &kept);
    last.thread_hit(ThreadHit::Resolve(second));
    assert_eq!(notes(&last), [(1, "B".into()), (3, "B".into())]);
}

/// A note no comment is proven to be the one of stays for the agent, whatever is done to the
/// comments: an older Cellix's where two say the same and an agent had the first's, also once
/// a line put in above has the first where the other's note says; and a numbered one whose
/// number is another comment's, as the comments' file was lost or is an older one (codex-review).
#[test]
fn a_note_that_may_be_anothers_is_left_alone() {
    use super::ThreadHit;
    for moved in [false, true] {
        let (dir, mut app) = project();
        let path = dir.path().join("queue.rs");
        fs::write(&path, "retry();\nretry();\nretry();\n").unwrap();
        app.open(&path).unwrap();
        let first = on_line(&mut app, 1, "B");
        app.comments.lock().unwrap().clear();
        let second = on_line(&mut app, 2, "B");
        app.finish().unwrap();
        let kept = fs::read_to_string(app.unsent_file()).unwrap();
        if moved {
            for thread in &mut app.threads {
                thread.line += 1;
            }
            app.save_threads();
        }
        let mut next = reopened(&dir, &as_0_41_kept(&kept));
        next.thread_hit(ThreadHit::Resolve(first));
        assert_eq!(notes(&next), [(2, "B".to_string())], "moved: {moved}");
        delete_card(&mut next, second);
        assert_eq!(notes(&next), [(2, "B".to_string())], "moved: {moved}");
    }

    // Its own comment as it was before an edit: the same number and time, and other words.
    let (dir, mut app, first, _) = alike();
    app.finish().unwrap();
    let kept = fs::read_to_string(app.unsent_file()).unwrap();
    app.threads[0].text = "Before an edit".into();
    app.save_threads();
    let mut next = reopened(&dir, &kept);
    next.thread_hit(ThreadHit::Resolve(first));
    assert_eq!(notes(&next).len(), 2);

    // The comments' file is gone, or has another comment by that number, when it's read.
    for there in [false, true] {
        let (dir, app, first, _) = alike();
        app.finish().unwrap();
        let kept = fs::read_to_string(app.unsent_file()).unwrap();
        let mut threads = app.threads.clone();
        threads.truncate(1);
        threads[0].text = "Another".into();
        threads[0].at -= 60;
        if !there {
            threads.clear();
        }
        cellix_review::threads::save(dir.path(), &threads).unwrap();
        let mut next = reopened(&dir, &kept);
        if !there {
            next.open(&dir.path().join("queue.rs")).unwrap();
            assert_eq!(on_line(&mut next, 5, "Another"), first);
            next.comments.lock().unwrap().pop();
        }
        let both = [(1, "B".to_string()), (3, "A".to_string())];
        edited(&mut next, first, "Reworded");
        assert_eq!(notes(&next), both, "there: {there}");
        delete_card(&mut next, first);
        assert_eq!(notes(&next), both, "there: {there}");
    }
}

/// A remote doc's comment with Sam's reply and two of the reviewer's drafts, A then B, and
/// B being posted.
fn posting() -> (TempDir, App, u32) {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let thread = &mut app.threads[0];
    for text in ["A", "B"] {
        let mut reply = cellix_review::threads::Reply::new("You", text);
        reply.remote = Some(Remote::draft());
        thread.replies.push(reply);
    }
    thread.replies[2].remote.as_mut().unwrap().state = Sent::Posting;
    let id = thread.id;
    (dir, app, id)
}

/// A reply deleted, and brought back or not, while one after it is being posted: the doc's
/// id goes to the one that was posted, wherever it stands by then (codex-review).
#[test]
fn a_posted_reply_gets_its_own_doc_id_wherever_it_stands() {
    for undone in [false, true] {
        let (_dir, mut app, id) = posting();
        let b = app.threads[0].replies[2].id;
        app.delete_reply(id, 1);
        if undone {
            app.undo_comment();
        }
        app.threads[0]
            .replies
            .push(cellix_review::threads::Reply::new("Claude Code", "C"));
        app.finish_post(id, Some(b), Ok(r#"{"id":"r-9"}"#.into()));
        for reply in &app.threads[0].replies {
            let doc_id = reply.remote.as_ref().map_or("", |r| &r.id);
            assert_eq!(
                doc_id == "r-9",
                reply.text == "B",
                "undone: {undone}, {reply:?}"
            );
        }
        assert_eq!(app.threads[0].replies.len(), if undone { 4 } else { 3 });
    }
}

/// What's being posted can't be deleted, nor the comment it's on, asked before the post began
/// or after: its end would have nowhere to go, and Undo would bring it back posting for good.
#[test]
fn what_is_being_posted_isnt_deleted() {
    use super::ThreadHit;
    let wait = "It's being posted: wait a moment";
    let (_dir, mut app, id) = posting();
    for hit in [ThreadHit::DeleteReply(id, 2), ThreadHit::Delete(id)] {
        app.thread_hit(hit);
        assert!(app.asking.is_none());
        assert_eq!(*app.message.borrow(), wait);
    }
    // Its post began while the question stood.
    for hit in [ThreadHit::DeleteReply(id, 2), ThreadHit::Delete(id)] {
        let state = |app: &mut App, state| {
            app.threads[0].replies[2].remote.as_mut().unwrap().state = state;
        };
        state(&mut app, Sent::Draft);
        app.thread_hit(hit);
        assert!(app.asking.is_some());
        state(&mut app, Sent::Posting);
        if app.route.enabled() {
            let _ = screen(&app);
            std::thread::sleep(super::DIALOG_ARM);
        }
        app.press_button("Delete");
        assert!(app.asking.is_none(), "{}", screen(&app).text());
        assert_eq!(*app.message.borrow(), wait);
        assert_eq!(app.threads[0].replies.len(), 3);
    }
}

fn editing_post(reply: Option<usize>) -> (TempDir, App, u32) {
    let (dir, mut app, id) = posting();
    // Editing a comment is available only on the reviewer's own card.
    if reply.is_none() {
        app.threads[0].author.clear();
        app.threads[0].remote = Some(Remote::draft());
    }
    app.threads[0].replies[2].text = "Second local reply".into();
    app.threads[0].replies[2].remote = Some(Remote::draft());
    (dir, app, id)
}

fn point_at_words(app: &mut App, text: &str) {
    let (x, y) = find(&screen(app), text);
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn edit_post(app: &mut App, id: u32, reply: Option<usize>) {
    if app.route.enabled() {
        let card = &app.threads[0];
        let text = reply.map_or(&card.text, |i| &card.replies[i].text).clone();
        if reply.is_some() {
            point_at_words(app, &text);
            let (x, y) = find(&screen(app), "Edit");
            click(app, x + 1, y);
        } else {
            let (x, y) = find(&screen(app), "Edit");
            click(app, x + 1, y);
        }
    } else {
        app.thread_hit(reply.map_or(super::ThreadHit::Edit(id), |n| {
            super::ThreadHit::EditReply(id, n)
        }));
    }
}

#[test]
fn save_and_cancel_sit_under_the_reply_being_edited_before_later_replies() {
    let (dir, mut app, id) = editing_post(Some(2));
    let mut later = cellix_review::threads::Reply::new("You", "Posted later");
    later.remote = Some(Remote::posted("later", 10));
    app.threads[0].replies.push(later.clone());
    edit_post(&mut app, id, Some(2));
    app.handle(Event::Key(KeyEvent::ctrl('a')));
    typed(&mut app, "Changed reply");
    let grid = screen(&app);
    let (_, edit) = find(&grid, "Changed reply");
    let (x, save) = find(&grid, "Save");
    let (_, cancel) = find(&grid, "Cancel");
    let (_, after) = find(&grid, "Posted later");
    assert!(
        edit < save && save == cancel && cancel < after,
        "{}",
        grid.text()
    );
    click(&mut app, x + 1, save);
    assert!(draft_words(&app).is_none(), "{}", screen(&app).text());
    let replies = &app.threads[0].replies;
    assert_eq!(replies[2].text, "Changed reply");
    assert_eq!(replies[3], later);
    assert_eq!(runs(dir.path()), 1);
}

fn draft_words(app: &App) -> Option<String> {
    app.route
        .window(|w| w.comment_draft().map(str::to_owned))
        .unwrap_or_else(|| app.dock.draft.as_ref().map(|d| d.text.to_string()))
}

fn edit_notice(app: &App) -> String {
    app.route
        .window(|w| w.said.clone().unwrap_or_default())
        .unwrap_or_else(|| app.message.borrow().to_string())
}

/// Words on their way to the doc aren't changed, by Edit, its Save or Polish: they'd be marked
/// Posted though the doc has the ones before. Refused at Save, they stay in the box, and are
/// saved once the post has failed (codex-review).
#[test]
fn words_being_posted_arent_changed() {
    use super::ThreadHit;
    let wait = "It's being posted: wait a moment";
    let state = |app: &mut App, reply: Option<usize>, state: Sent| {
        let thread = &mut app.threads[0];
        let remote = match reply {
            None => &mut thread.remote,
            Some(n) => &mut thread.replies[n].remote,
        };
        remote.as_mut().unwrap().state = state;
    };
    let words = |app: &App, reply: Option<usize>| match reply {
        None => app.threads[0].text.clone(),
        Some(n) => app.threads[0].replies[n].text.clone(),
    };
    for reply in [None, Some(2)] {
        let (_dir, mut app, id) = editing_post(reply);
        let edit = || reply.map_or(ThreadHit::Edit(id), |n| ThreadHit::EditReply(id, n));
        let before = words(&app, reply);

        state(&mut app, reply, Sent::Posting);
        app.thread_hit(edit());
        assert!(app.dock.draft.is_none(), "{reply:?}");
        assert_eq!(*app.message.borrow(), wait);
        polished(&mut app, reply);
        let said = app.threads.clone();
        app.say("");
        app.use_polish(id, reply);
        assert_eq!(*app.message.borrow(), wait);
        assert_eq!(app.threads, said, "Polish's words were taken");

        // Its post begins while the words are changed.
        state(&mut app, reply, Sent::Draft);
        edit_post(&mut app, id, reply);
        app.handle(Event::Key(KeyEvent::ctrl('a')));
        typed(&mut app, "Other words");
        state(&mut app, reply, Sent::Posting);
        key(&mut app, Key::Enter);
        assert_eq!(edit_notice(&app), wait);
        assert_eq!(words(&app, reply), before);
        assert_eq!(draft_words(&app).as_deref(), Some("Other words"));

        let why = "no answer".to_string();
        state(&mut app, reply, Sent::Failed { why });
        key(&mut app, Key::Enter);
        assert!(draft_words(&app).is_none(), "{}", screen(&app).text());
        assert_eq!(words(&app, reply), "Other words");
    }
}

/// Polish's words for the first comment, or a reply of it, other than its own.
fn polished(app: &mut App, reply: Option<usize>) {
    let words = Some(cellix_review::threads::Polished {
        text: "Polished words".to_string(),
        by: "Claude Code".to_string(),
        from: 0,
        on: String::new(),
    });
    let thread = &mut app.threads[0];
    match reply {
        None => thread.polished = words,
        Some(n) => thread.replies[n].polished = words,
    }
}

/// Words the doc has are changed by neither Edit's Save, first pressed while they were posted
/// or after, nor Polish, whose words go as the post ends. What was typed stays in the box, and
/// Enter sends it as a new reply (codex-review).
#[test]
fn words_the_doc_has_arent_changed() {
    for (reply, saved_during) in [
        (None, true),
        (None, false),
        (Some(2), true),
        (Some(2), false),
    ] {
        let (_dir, mut app, id) = editing_post(reply);
        let of = reply.map(|n: usize| app.threads[0].replies[n].id);
        let set = |app: &mut App, state: Sent| {
            let thread = &mut app.threads[0];
            let remote = match reply {
                None => &mut thread.remote,
                Some(n) => &mut thread.replies[n].remote,
            };
            remote.as_mut().unwrap().state = state;
        };
        app.threads[0].replies[2].remote = Some(Remote::draft());
        set(&mut app, Sent::Draft);
        polished(&mut app, reply);
        edit_post(&mut app, id, reply);
        app.handle(Event::Key(KeyEvent::ctrl('a')));
        typed(&mut app, "Other words");
        set(&mut app, Sent::Posting);
        if saved_during {
            key(&mut app, Key::Enter);
        }
        app.finish_post(id, of, Ok(r#"{"id":"r-9"}"#.into()));
        let posted = app.threads.clone();
        let left = match reply {
            None => &posted[0].polished,
            Some(n) => &posted[0].replies[n].polished,
        };
        assert!(
            left.is_none(),
            "{reply:?}: Polish's words outlast the draft"
        );

        key(&mut app, Key::Enter);
        assert_eq!(app.threads, posted, "{reply:?}, {saved_during}");
        let said = edit_notice(&app);
        assert!(said.contains("as it was"), "{said}");
        assert_eq!(draft_words(&app).as_deref(), Some("Other words"));

        // A suggestion left from before, as an older Cellix leaves a reply's, isn't taken.
        polished(&mut app, reply);
        let before = app.threads.clone();
        app.say("");
        app.use_polish(id, reply);
        assert_eq!(app.threads, before, "{reply:?}: Polish's words were taken");
        assert!(app.message.borrow().contains("as it was"));

        key(&mut app, Key::Enter);
        assert!(draft_words(&app).is_none(), "{}", screen(&app).text());
        let now = &app.threads[0];
        assert_eq!(now.replies.len(), before[0].replies.len() + 1);
        let new = now.replies.last().unwrap();
        assert_eq!(new.text, "Other words");
        assert!(new.remote.as_ref().unwrap().unposted());
        assert_eq!(now.text, before[0].text);
    }
}

/// Two replies alike in all they say are still two: the first deleted and undone, an agent is
/// told neither again. So through the file as 0.41.2 writes it too, which has nothing of which
/// reply is which, as this Cellix's has nothing (codex-review).
#[test]
fn two_replies_alike_are_told_apart_by_undo() {
    let (dir, mut app) = commented(ASKED);
    let mut twins = [(); 2].map(|()| cellix_review::threads::Reply::new("Claude Code", "Done."));
    twins[1].at = twins[0].at;
    assert_eq!(twins[0], twins[1]);
    assert_ne!(twins[0].id, twins[1].id);
    app.threads[0].replies = twins.to_vec();
    app.save_threads();
    let file = dir.path().join(".cellix/threads.json");
    let written: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    for reply in written[0]["replies"].as_array().unwrap() {
        let mut keys: Vec<_> = reply.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["at", "author", "text"], "as 0.41.2 writes it");
    }
    let mut app = App::new(dir.path().to_path_buf(), (210, 46));
    assert_eq!(app.threads[0].replies, twins);
    app.threads[0].told = Some(1);
    let kept = app.threads[0].replies.iter().map(|r| r.id);
    let kept: Vec<_> = kept.collect();
    assert_ne!(kept[0], kept[1]);
    let id = app.threads[0].id;
    app.delete_reply(id, 0);
    assert_eq!(app.threads[0].told, Some(0));
    assert_eq!(app.threads[0].replies[0].id, kept[1]);
    app.undo_comment();
    assert_eq!(app.threads[0].told, Some(1));
    let back: Vec<_> = app.threads[0].replies.iter().map(|r| r.id).collect();
    assert_eq!(back, kept);
}

/// Delete's question names the button that brings it back, which works with a reply begun on
/// another comment, and leaves that as it was: the key goes to the reply then. The status and
/// the pane's row name a key only while it would undo, and the one it's bound to (codex-review).
#[test]
fn undo_is_named_by_the_button_and_by_a_key_only_where_it_reaches() {
    use super::ThreadHit;
    let (_dir, mut app) = commented(ASKED);
    comment(&mut app, "holiday week", "Which week exactly?");
    app.dock.show_comments();
    let (first, second) = (app.threads[0].id, app.threads[1].id);
    let state = app.route.enabled();
    if state {
        numbered_card(&mut app, first, "Reply");
    } else {
        app.thread_hit(ThreadHit::Reply(first));
    }
    typed(&mut app, "Half a thou");
    let asked = if state {
        numbered_card(&mut app, second, "Delete");
        app.route
            .comment_question()
            .unwrap_or_else(|| panic!("{}", screen(&app).text()))
            .detail
    } else {
        app.thread_hit(ThreadHit::Delete(second));
        app.asking.as_ref().unwrap().detail.clone()
    };
    assert!(
        asked.ends_with("press Undo at the top of Comments to bring it back."),
        "{asked}"
    );
    if state {
        confirm_delete(&mut app, second, None);
    } else {
        app.press_button("Delete");
    }
    let said = edit_notice(&app);
    assert_eq!(
        said,
        "Comment deleted \u{b7} Undo is at the top of Comments"
    );
    let shown = screen(&app).text();
    assert!(
        shown.contains("Comment deleted") && !shown.contains("Ctrl+Z"),
        "{shown}"
    );
    press_undo(&mut app);
    assert_eq!(app.threads.len(), 2);
    assert_eq!(draft_words(&app).as_deref(), Some("Half a thou"));

    // Nothing being written, and Undo on a key of the person's.
    key(&mut app, Key::Esc);
    let own = ("Undo".to_string(), vec!["Ctrl+Alt+U".to_string()]);
    app.settings.keybindings.extend([own]);
    app.workflow.keys = crate::keys::Bindings::new(&app.settings.keybindings);
    if state {
        numbered_card(&mut app, second, "Resolve");
    } else {
        app.thread_hit(ThreadHit::Resolve(second));
    }
    let said = edit_notice(&app);
    assert_eq!(said, "Comment resolved \u{b7} Undo (Ctrl+Alt+U)");
    let shown = screen(&app).text();
    assert!(shown.contains("Comment resolved (Ctrl+Alt+U)"), "{shown}");
}

/// Deleting a reply the doc has takes it from this machine alone, and says so.
#[test]
fn deleting_a_reply_the_doc_has_says_a_sync_can_bring_it_back() {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    let id = app.threads[0].id;
    app.thread_hit(crate::threads::Hit::DeleteReply(id, 0));
    let asked = app.asking.as_ref().unwrap().detail.clone();
    assert!(
        asked.starts_with("Deletes it here only; the next Sync can bring it back."),
        "{asked}"
    );
}

/// Keeps the project's comments from being written, by a file where their folder was.
fn blocked(dir: &TempDir) {
    fs::rename(dir.path().join(".cellix"), dir.path().join("aside")).unwrap();
    fs::write(dir.path().join(".cellix"), "in the way").unwrap();
}

fn unblocked(dir: &TempDir) {
    fs::remove_file(dir.path().join(".cellix")).unwrap();
    fs::rename(dir.path().join("aside"), dir.path().join(".cellix")).unwrap();
}

const UNSAVED: &str = "Your comments aren't saved yet";
const LOSING: &str = "Quit without your comments?";

/// What the status says, which is that the comments couldn't be saved.
fn unsaved_why(app: &App) -> String {
    let said = app.message.borrow().to_string();
    assert!(said.contains("aren't saved"), "{said}");
    said
}

fn asked_title(app: &App) -> Option<String> {
    app.asking.as_ref().map(|q| q.title.to_string())
}

/// Undo whose comments can't be written says that, not "Undid", and the pane says it while it
/// stands. The write alone is tried again, by the tick and before a quit, which asks; once it
/// can be, what was undone is there when the project is opened again (codex-review).
#[test]
fn an_undo_that_cant_be_saved_is_said_and_saved_once_it_can_be() {
    use super::ThreadHit;
    let (dir, mut app) = commented(ASKED);
    let id = app.threads[0].id;
    app.thread_hit(ThreadHit::Delete(id));
    app.press_button("Delete");
    blocked(&dir);
    app.undo_comment();
    unsaved_why(&app);
    assert!(screen(&app).text().contains(UNSAVED));
    assert!(app.keep_state_said().is_err());
    unsaved_why(&app);
    assert!(screen(&app).text().contains(UNSAVED));
    app.run(Command::Quit);
    assert!(!app.quit);
    assert_eq!(asked_title(&app).as_deref(), Some(LOSING));
    app.press_button("Cancel");
    assert_eq!(app.threads.len(), 1);

    // An action of its own is said the same way.
    app.thread_hit(ThreadHit::Resolve(id));
    unsaved_why(&app);
    app.undo_comment();

    unblocked(&dir);
    assert!(cellix_review::threads::load(dir.path()).unwrap().is_empty());
    app.keep_state_said().unwrap();
    assert!(!screen(&app).text().contains(UNSAVED));
    let again = App::new(dir.path().to_path_buf(), (210, 46));
    assert_eq!(again.threads.len(), 1);
    assert_eq!(again.threads[0].text, ASKED);
    app.run(Command::Quit);
    assert!(app.quit);
}

/// Quit Anyway is for the comments as they were when it was asked: with a reply come since, it
/// asks again. And it tries the save once more, which may work by then (codex-review).
#[test]
fn quit_anyway_answers_for_the_comments_it_was_asked_of() {
    for saves_by_then in [false, true] {
        let (dir, mut app) = commented(ASKED);
        let id = app.threads[0].id;
        blocked(&dir);
        app.thread_hit(super::ThreadHit::Resolve(id));
        app.run(Command::Quit);
        assert_eq!(asked_title(&app).as_deref(), Some(LOSING));
        answered(&mut app, ASKED, "A reply while it asks");
        if saves_by_then {
            unblocked(&dir);
        } else {
            app.press_button("Quit Anyway");
            assert!(!app.quit, "the reply wasn't answered for");
            assert_eq!(asked_title(&app).as_deref(), Some(LOSING));
            assert!(app.threads_unsaved.borrow().is_some());
        }
        app.press_button("Quit Anyway");
        assert!(app.quit);
        app.finish().unwrap();
        if !saves_by_then {
            unblocked(&dir);
        }
        let kept = cellix_review::threads::load(dir.path()).unwrap();
        assert_eq!(kept[0].replies.len(), usize::from(saves_by_then));
    }
}

/// Quit's Don't Save throws a file's edits away only as the quit happens. With the comments'
/// question after it cancelled, or answered and the quit refused, they're kept on disk by every
/// tick, and are there when Cellix is opened again after a hang-up (codex-review).
#[test]
fn edits_not_saved_at_a_quit_that_doesnt_happen_are_kept() {
    for refused in [false, true] {
        let (dir, mut app) = commented(ASKED);
        let path = dir.path().join("notes.txt");
        fs::write(&path, "as saved\n").unwrap();
        app.restore_state();
        app.open(&path).unwrap();
        focus_file(&mut app, &path);
        typed(&mut app, "Unsaved words ");
        assert!(
            app.editors
                .iter()
                .any(|e| e.buffer.path() == Some(path.as_path())
                    && e.buffer.text().contains("Unsaved words"))
        );
        blocked(&dir);
        let id = app.threads[0].id;
        app.thread_hit(super::ThreadHit::Resolve(id));
        app.run(Command::Quit);
        app.press_button("Don't Save");
        assert_eq!(asked_title(&app).as_deref(), Some(LOSING));
        let _ = app.keep_state_said();
        if refused {
            // Another change to the comments: the answer isn't theirs, so it asks again.
            answered(&mut app, ASKED, "Meanwhile");
            app.press_button("Quit Anyway");
            assert!(!app.quit);
            let _ = app.keep_state_said();
        }
        app.press_button("Cancel");
        let _ = app.keep_state_said();
        drop(app);
        unblocked(&dir);
        let mut next = App::new(dir.path().to_path_buf(), (210, 46));
        next.restore_state();
        let texts: Vec<String> = next.editors.iter().map(|e| e.buffer.text()).collect();
        assert!(
            texts.iter().any(|t| t.contains("Unsaved words")),
            "refused: {refused}, {texts:?}"
        );
    }
}

/// On a server, its last window's quit: the copy on disk loses what Don't Save threw away last,
/// once nothing else refuses the quit. Refused as the comments can't be written, the file on
/// disk has the edits and their Undo right then, with no tick between, and a Cellix that opens
/// from it has them; so does one refused after they went. A quit that happens leaves them out
/// (codex-review).
#[test]
fn a_served_quit_refused_after_dont_save_leaves_the_edits_on_disk() {
    let served = || {
        let (dir, mut app) = commented(ASKED);
        let path = dir.path().join("notes.txt");
        fs::write(&path, "as saved\n").unwrap();
        app.restore_state();
        app.served = true;
        app.view.steady = true;
        app.open(&path).unwrap();
        focus_file(&mut app, &path);
        typed(&mut app, "Unsaved words ");
        assert!(
            app.editors
                .iter()
                .any(|e| e.buffer.path() == Some(path.as_path())
                    && e.buffer.text().contains("Unsaved words"))
        );
        app.keep_state_said().unwrap();
        (dir, app)
    };
    let on_disk = |app: &App| fs::read_to_string(app.state_file()).unwrap();
    let has_them = |dir: &TempDir| {
        let mut next = App::new(dir.path().to_path_buf(), (210, 46));
        next.restore_state();
        let find = |app: &App| {
            let mut texts = app.editors.iter().map(|e| e.buffer.text());
            texts.find(|t| t.contains("as saved"))
        };
        assert!(find(&next).unwrap().contains("Unsaved words"));
        next.open(&dir.path().join("notes.txt")).unwrap();
        focus_file(&mut next, &dir.path().join("notes.txt"));
        // The restored history has one step per word and one per space,
        // including the trailing space. Check each transition on both routes.
        for prefix in ["Unsaved words", "Unsaved ", "Unsaved", ""] {
            next.run(Command::Undo);
            assert_eq!(find(&next).unwrap(), format!("{prefix}as saved\n"));
        }
        for _ in 0..5 {
            next.run(Command::Undo);
        }
        assert_eq!(find(&next).unwrap(), "as saved\n", "Undo went on");
    };

    let (dir, mut app) = served();
    blocked(&dir);
    let id = app.threads[0].id;
    app.thread_hit(super::ThreadHit::Resolve(id));
    app.run(Command::Quit);
    app.press_button("Don't Save");
    assert!(!app.quit && !app.letting_go(), "the quit was refused");
    assert!(on_disk(&app).contains("Unsaved words"), "{}", on_disk(&app));
    drop(app);
    unblocked(&dir);
    has_them(&dir);

    // Refused by what the server looks at last, after they went.
    let (dir, mut app) = served();
    app.discarded = app.shown_unsaved(&[]);
    assert!(app.throw_discarded(&|| true).unwrap());
    assert!(!on_disk(&app).contains("Unsaved words"));
    app.quit_let_go();
    assert!(on_disk(&app).contains("Unsaved words"));
    drop(app);
    has_them(&dir);

    // Not refused: they're gone, once and for all.
    let (_dir, mut app) = served();
    app.discarded = app.shown_unsaved(&[]);
    assert!(app.detach_served() == super::LetGo::Done);
    assert!(!on_disk(&app).contains("Unsaved words"));
}

/// A number is never given to a second comment, though the first was deleted and has left
/// Undo's list, by which a note or a question would take one for the other (codex-review).
#[test]
fn a_deleted_comments_number_is_never_given_again() {
    use super::ThreadHit;
    let (_dir, mut app, first, second) = alike();
    app.thread_hit(ThreadHit::Delete(second));
    app.press_button("Delete");
    for _ in 0..15 {
        app.thread_hit(ThreadHit::Resolve(first));
        app.thread_hit(ThreadHit::Reopen(first));
    }
    assert!(on_line(&mut app, 5, "A new one") > second);
}

/// A save tried again never goes over what another program wrote meanwhile, there or not
/// before, nor over a file that couldn't be read: the comments here stay unsaved, and it's
/// said why, in sight and at the quit. With it gone, they're saved (codex-review).
#[test]
fn comments_are_never_written_over_a_file_that_is_anothers() {
    let newer = |dir: &TempDir, text: &str| {
        let folder = dir.path().join(".cellix");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("threads.json"), text).unwrap();
    };
    let code = |app: &mut App, dir: &TempDir| {
        let path = dir.path().join("queue.rs");
        fs::write(&path, "retry();\n").unwrap();
        app.open(&path).unwrap();
        on_line(app, 1, "Mine");
        app.dock.show_comments();
    };
    for (before, there, why) in [
        // Read, then written by another while a save failed.
        (
            "retried",
            "[]",
            "Another program changed the comments file.",
        ),
        (
            "missing",
            "[]",
            "Another program changed the comments file.",
        ),
        ("unread", "{ nope", "The comments file can't be read."),
    ] {
        let (dir, mut app) = if before == "retried" {
            let (dir, mut app) = commented(ASKED);
            blocked(&dir);
            app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
            unsaved_why(&app);
            unblocked(&dir);
            newer(&dir, there);
            (dir, app)
        } else {
            let (dir, mut app) = project();
            if before == "unread" {
                newer(&dir, there);
                app = App::new(dir.path().to_path_buf(), (210, 46));
            } else {
                newer(&dir, there);
            }
            code(&mut app, &dir);
            (dir, app)
        };
        let file = dir.path().join(".cellix/threads.json");
        if before == "retried" {
            // The copy failed with the save, a moment ago: that stands until it's tried again.
            let clock = app.stop_clock();
            assert!(app.keep_state_said().is_err());
            let said = unsaved_why(&app);
            assert!(said.contains("couldn't be kept in another file"), "{said}");
            clock.advance(super::ASIDE_AGAIN);
        }
        // They're on disk in a file of their own, so nothing has to stay for them.
        app.keep_state_said().unwrap();
        let copy = fs::read(dir.path().join(".cellix/threads.mine-1.json")).unwrap();
        assert_eq!(copy, serde_json::to_vec_pretty(&app.threads).unwrap());
        let said = unsaved_why(&app);
        assert!(said.contains(why), "{before}: {said}");
        assert!(
            said.contains("kept in .cellix/threads.mine-1.json"),
            "{said}"
        );
        let stands = "yours aren't saved.";
        assert!(screen(&app).text().contains(stands), "{before}");
        assert_eq!(fs::read_to_string(&file).unwrap(), there, "{before}");
        app.run(Command::Quit);
        assert!(!app.quit, "{before}");
        let asked = if before == "unread" { ASIDE } else { WHOSE };
        assert_eq!(asked_title(&app).as_deref(), Some(asked), "{before}");
        app.press_button("Cancel");

        fs::remove_file(&file).unwrap();
        app.keep_state_said().unwrap();
        let kept = cellix_review::threads::load(dir.path()).unwrap();
        assert_eq!(kept.len(), app.threads.len(), "{before}");
        assert!(!screen(&app).text().contains(stands), "{before}");
    }
}

const WHOSE: &str = "Keep your comments or theirs?";
const ASIDE: &str = "Put the comments file aside?";

/// Another program's comments in place of the project's: one, with the number of the first
/// here and other words.
fn replaced(dir: &TempDir, app: &App) -> Vec<cellix_review::threads::Thread> {
    let mut other = app.threads[0].clone();
    other.text = "Another set's".to_string();
    other.at += 1000;
    other.resolved = false;
    other.replies.clear();
    let theirs = vec![other];
    let text = serde_json::to_string(&theirs).unwrap();
    fs::write(dir.path().join(".cellix/threads.json"), text).unwrap();
    theirs
}

/// Edits that can't be kept, as another Cellix has the folder's lock, are told though the
/// comments fail beside them: first, with the comments behind. Once the comments are saved, the
/// lock taken still, the edits' warning stands, where "Comments saved" was the last word and the
/// edits went without a copy in silence (codex-review on #405). It's said once for each.
#[cfg(unix)]
#[test]
fn edits_without_a_copy_are_told_beside_the_comments_and_after_them() {
    const EDITS: &str = "Unsaved edits couldn't be kept on disk (another Cellix";
    let (dir, mut app) = commented(ASKED);
    app.tick();
    let clock = app.stop_clock();
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(app.state_file().with_extension("lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let notes = dir.path().join("notes.txt");
    fs::write(&notes, "a line\n").unwrap();
    app.open(&notes).unwrap();
    focus_file(&mut app, &notes);
    typed(&mut app, "EDIT ");
    assert!(app.editors.iter().any(|e| e.holds_unsaved()), "not typed");
    replaced(&dir, &app);
    app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
    assert!(app.threads_unsaved.borrow().is_some());
    assert!(
        app.threads_kept(),
        "the comments are safe in their own file"
    );
    app.asking = None;
    app.tick();
    assert!(
        !app.message.borrow().contains(EDITS),
        "said before its time"
    );
    clock.advance(super::LOCK_TAKEN);
    app.tick();
    let said = app.message.borrow().clone();
    let edits = said.find(EDITS).expect(&said);
    let comments = said.find("They're kept in").expect(&said);
    assert!(edits < comments, "{said}");

    // The comments go in their file after all, with the lock still taken.
    fs::remove_file(dir.path().join(".cellix/threads.json")).unwrap();
    app.tick();
    assert!(app.threads_unsaved.borrow().is_none(), "not saved");
    let said = app.message.borrow().clone();
    assert!(said.starts_with(EDITS), "{said}");
    assert!(!said.contains("They're kept in"), "{said}");
    app.say("something else");
    app.tick();
    assert_eq!(*app.message.borrow(), "something else", "said twice");

    lock.unlock().unwrap();
    app.tick();
    assert!(!app.holds_unkept());
    let kept = fs::read_to_string(app.state_file()).unwrap();
    assert!(kept.contains("EDIT a line"), "{kept}");
}

fn in_file(dir: &TempDir) -> Vec<String> {
    let threads = cellix_review::threads::load(dir.path()).unwrap();
    threads.into_iter().map(|t| t.text).collect()
}

fn texts(app: &App) -> Vec<&str> {
    app.threads.iter().map(|t| t.text.as_str()).collect()
}

/// With nothing unsaved here, the comments another program wrote are taken in, and they're
/// another set though a number is the same: Undo does nothing to them, and a note waiting for
/// an agent isn't the new comment's (codex-review).
#[test]
fn comments_changed_elsewhere_are_taken_in_as_another_set() {
    let (dir, mut app, first, second) = alike();
    app.tick();
    app.thread_hit(super::ThreadHit::Resolve(second));
    replaced(&dir, &app);
    app.tick();
    assert_eq!(texts(&app), ["Another set's"]);
    app.undo_comment();
    assert_eq!(texts(&app), ["Another set's"]);
    assert_eq!(in_file(&dir), ["Another set's"]);
    // Its words still go to an agent, and nothing done to the new one takes them along.
    app.thread_hit(super::ThreadHit::Resolve(first));
    assert_eq!(notes(&app), [(1, "B".to_string())]);
    // No number of the set before is given again.
    assert!(on_line(&mut app, 5, "Mine") > second);
}

/// A comment that's the same in the other set, by its time and words, keeps its note.
#[test]
fn a_note_stays_its_comments_where_the_other_set_has_it() {
    let (dir, mut app, first, _) = alike();
    app.tick();
    let kept = serde_json::to_string(&app.threads[..1]).unwrap();
    fs::write(dir.path().join(".cellix/threads.json"), kept).unwrap();
    app.tick();
    assert_eq!(texts(&app), ["B"]);
    app.thread_hit(super::ThreadHit::Resolve(first));
    assert_eq!(notes(&app), [(3, "A".to_string())]);
}

/// Delete asked of #1 with the file then replaced by one with another #1: the answer is about
/// the one that was shown, and the new #1 stays, whether it's taken in before the answer or
/// after (codex-review).
#[test]
fn a_question_about_a_comment_is_never_answered_on_another_sets() {
    use super::ThreadHit;
    let (dir, mut app) = commented(ASKED);
    app.tick();
    let id = app.threads[0].id;
    app.thread_hit(ThreadHit::Delete(id));
    replaced(&dir, &app);
    app.tick();
    assert_eq!(texts(&app), [ASKED], "taken in under a question");
    app.press_button("Delete");
    assert_eq!(in_file(&dir), ["Another set's"]);
    assert_eq!(asked_title(&app).as_deref(), Some(WHOSE));
    app.press_button("Take Theirs");
    assert_eq!(texts(&app), ["Another set's"]);

    app.thread_hit(ThreadHit::Delete(id));
    let theirs = app.threads.clone();
    let file = app.threads_file.borrow().clone();
    app.take_threads(theirs, file);
    app.press_button("Delete");
    assert_eq!(texts(&app), ["Another set's"], "deleted by an old answer");
}

fn assert_detached(app: &App) {
    let grid = screen(app);
    let thread = app
        .route
        .window(|w| w.comment_draft_thread())
        .unwrap_or_else(|| app.dock.draft.as_ref().expect("the words are gone").thread);
    assert_eq!(thread, None);
    assert_eq!(draft_words(app).unwrap().trim(), "Half written");
    assert!(grid.text().contains("Half written"), "{}", grid.text());
}

/// Nothing is taken in while something is being written. Sent, it finds the file changed and
/// asks; with theirs taken, what's being written on a comment that's gone stays in its box and
/// goes as a new comment (codex-review).
#[test]
fn words_being_written_outlast_a_change_of_the_comments() {
    use super::ThreadHit;
    for hit in [ThreadHit::Reply, ThreadHit::Edit] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        let id = app.threads[0].id;
        if app.route.enabled() {
            numbered_card(
                &mut app,
                id,
                if matches!(hit(id), ThreadHit::Reply(_)) {
                    "Reply"
                } else {
                    "Edit"
                },
            );
        } else {
            app.thread_hit(hit(id));
        }
        app.handle(Event::Key(KeyEvent::ctrl('a')));
        typed(&mut app, "Half written");
        replaced(&dir, &app);
        app.tick();
        assert_eq!(texts(&app), [ASKED]);
        let (theirs, file) = cellix_review::threads::read(dir.path());
        app.take_threads(theirs.unwrap(), file);
        assert_detached(&app);
        assert_eq!(texts(&app), ["Another set's"]);
        key(&mut app, Key::Enter);
        assert_eq!(texts(&app), ["Another set's", "Half written"]);
        assert_eq!(app.threads[1].quote, app.threads[0].quote);
        assert!(app.threads[0].replies.is_empty());
    }
}

/// The project's doc read, with the comments `texts` on it, and Claude Code holding every post
/// till `go` is there.
fn held_posts(texts: &[&str]) -> (TempDir, App) {
    let (dir, mut app) = project();
    stand_in(dir.path());
    read_doc(dir.path(), &mut app);
    for (words, text) in ["slow consumer", "holiday week"].into_iter().zip(texts) {
        comment(&mut app, words, text);
    }
    app.tick();
    holding_stand_in(dir.path(), r#"{"id": "c-41"}"#);
    (dir, app)
}

/// The comments file as another program leaves it, once `change` was made to what's there.
fn elsewhere(dir: &TempDir, change: impl Fn(&mut Vec<cellix_review::threads::Thread>)) {
    let mut threads = cellix_review::threads::load(dir.path()).unwrap();
    change(&mut threads);
    let text = serde_json::to_string(&threads).unwrap();
    fs::write(dir.path().join(".cellix/threads.json"), text).unwrap();
}

fn posting_state(threads: &[cellix_review::threads::Thread], text: &str) -> Remote {
    let its = threads.iter().find(|t| t.text == text).unwrap();
    its.remote.clone().unwrap()
}

/// This Cellix's post goes on with its comment where the set taken in has the very same, and
/// its end is that one's. Where another has its number, nothing of it is written there, and the
/// end is only said (codex-review).
#[test]
fn a_posts_end_is_its_own_comments_in_whatever_set() {
    for same in [true, false] {
        let (dir, mut app) = held_posts(&["Mine", "The other"]);
        let id = ours(&app, "Mine").id;
        app.post_remote(id, None);
        assert_eq!(app.remote.posts.len(), 1);
        elsewhere(&dir, |threads| {
            let its = threads.iter_mut().find(|t| t.id == id).unwrap();
            if !same {
                its.text = "Not mine".to_string();
                its.remote = Some(Remote::draft());
            }
        });
        let (theirs, file) = cellix_review::threads::read(dir.path());
        app.take_threads(theirs.unwrap(), file);
        let now = if same { "Mine" } else { "Not mine" };
        assert_eq!(posting_state(&app.threads, now).posting(), same);
        fs::write(dir.path().join("go"), "").unwrap();
        until(&mut app, "ended the post", |app| {
            app.remote.posts.is_empty()
        });
        let its = posting_state(&app.threads, now);
        let said = app.message.borrow().to_string();
        if same {
            assert_eq!(its.id, "c-41");
            assert!(matches!(its.state, Sent::Posted { .. }), "{its:?}");
        } else {
            assert_eq!(its, Remote::draft());
            assert!(
                said.starts_with("Posted your comment to the doc. "),
                "{said}"
            );
        }
    }
}

/// A reply's post ends on no other reply: with two alike here, of one second, and only the
/// first in the set taken in; nor on its own under another of the doc's comments than the one
/// it was sent under. The end is only said (codex-review).
#[test]
fn a_replys_post_ends_on_no_other_reply_or_parent() {
    for alike in [true, false] {
        let (dir, mut app) = held_posts(&["Mine"]);
        let id = ours(&app, "Mine").id;
        let its = app.threads.iter_mut().find(|t| t.id == id).unwrap();
        its.remote = Some(Remote::posted("c-1", 1));
        let mut reply = cellix_review::threads::Reply::new(cellix_review::threads::YOU, "Same");
        reply.remote = Some(Remote::draft());
        its.replies.push(reply.clone());
        if alike {
            let mut second = cellix_review::threads::Reply::new(&reply.author, "Same");
            (second.at, second.remote) = (reply.at, reply.remote.clone());
            its.replies.push(second);
        }
        let sent = its.replies.len() - 1;
        app.post_remote(id, Some(sent));
        assert_eq!(app.remote.posts.len(), 1);
        elsewhere(&dir, |threads| {
            let its = threads.iter_mut().find(|t| t.id == id).unwrap();
            if alike {
                its.replies.truncate(1);
            } else {
                its.remote = Some(Remote::posted("c-9", 1));
            }
        });
        let (theirs, file) = cellix_review::threads::read(dir.path());
        app.take_threads(theirs.unwrap(), file);
        fs::write(dir.path().join("go"), "").unwrap();
        until(&mut app, "ended the post", |app| {
            app.remote.posts.is_empty()
        });
        let its = app.threads.iter().find(|t| t.id == id).unwrap();
        let state = &its.replies[0].remote.as_ref().unwrap().state;
        assert!(
            !matches!(state, Sent::Posted { .. }),
            "alike: {alike}: {state:?}"
        );
        let said = app.message.borrow().to_string();
        assert!(said.starts_with("Posted your reply to the doc. "), "{said}");
    }
}

/// A comment the file says is being posted, by no post of this Cellix's, may be another's
/// still under way, or one that never ended. It's neither failed nor posting here: the card
/// says it may have been posted, with a post of one's own or without, as it does at a start;
/// the file goes on saying what it said, and only a press posts it again (codex-review).
#[test]
fn a_post_of_another_cellix_is_neither_failed_nor_left_posting() {
    const DOUBT: &str = "Look in the document first: Retry could post it twice.";
    for own in [true, false] {
        let (dir, mut app) = held_posts(&["Mine", "Theirs"]);
        if own {
            app.post_remote(ours(&app, "Mine").id, None);
        }
        elsewhere(&dir, |threads| {
            let its = threads.iter_mut().find(|t| t.text == "Theirs").unwrap();
            its.remote.as_mut().unwrap().state = Sent::Posting;
        });
        let (theirs, file) = cellix_review::threads::read(dir.path());
        app.take_threads(theirs.unwrap(), file);
        assert_eq!(posting_state(&app.threads, "Mine").posting(), own);
        for again in [false, true] {
            if again {
                app = App::new(dir.path().to_path_buf(), (210, 46));
                let path = remote::doc_file(&remote::slug(LINK));
                app.open(&dir.path().join(path)).unwrap();
                show_comments(&mut app);
            }
            let text = screen(&app).text();
            assert!(text.contains(DOUBT), "own: {own}, again: {again}: {text}");
            assert!(!text.contains("Couldn't post it"), "{text}");
            app.save_threads();
            let kept = cellix_review::threads::load(dir.path()).unwrap();
            assert_eq!(posting_state(&kept, "Theirs").state, Sent::Posting);
        }
        assert!(app.remote.posts.is_empty());
        fs::write(dir.path().join("go"), "").unwrap();
    }

    // Not with Post All Drafts, nor by itself; by its own press.
    let (dir, mut app) = held_posts(&["Mine", "Theirs"]);
    elsewhere(&dir, |threads| {
        let its = threads.iter_mut().find(|t| t.text == "Theirs").unwrap();
        its.remote.as_mut().unwrap().state = Sent::Posting;
    });
    app.tick();
    let id = ours(&app, "Theirs").id;
    assert!(!ours(&app, "Theirs").unposted());
    app.post_remote(id, None);
    assert!(posting_state(&app.threads, "Theirs").posting());
    fs::write(dir.path().join("go"), "").unwrap();
    until(&mut app, "ended the post", |app| {
        app.remote.posts.is_empty()
    });
    assert_eq!(posting_state(&app.threads, "Theirs").id, "c-41");
}

/// The card of a comment, or a reply, that may have been posted has Open in Doc first and
/// filled, and Retry plain, as that could post it twice; with no link to open, Retry is plain
/// all the same. The head counts it as neither posted nor a draft (the ui-expert on 0.41.4).
#[test]
fn a_comment_that_may_have_been_posted_is_looked_for_first() {
    for reply in [false, true] {
        let (dir, mut app) = held_posts(&["Mine", "Theirs"]);
        elsewhere(&dir, |threads| {
            let its = threads.iter_mut().find(|t| t.text == "Theirs").unwrap();
            let posting = Remote {
                state: Sent::Posting,
                ..Remote::default()
            };
            if reply {
                let mut said = cellix_review::threads::Reply::new("You", "Said under it");
                said.remote = Some(posting);
                its.replies.push(said);
                // On the doc, by its id there, which a reply goes under.
                let on = its.remote.as_mut().unwrap();
                (on.id, on.state) = ("c-7".to_string(), Sent::Posted { at: 1 });
            } else {
                its.remote = Some(posting);
            }
        });
        let (theirs, file) = cellix_review::threads::read(dir.path());
        app.take_threads(theirs.unwrap(), file);
        let words = if reply { "Said under it" } else { "Theirs" };
        // Its row of buttons: Retry's, under the warning, which says Retry too.
        let button = |grid: &Grid, label: &str| {
            let (_, top) = find(grid, words);
            let (_, warned) = find_from(grid, "twice.", top).unwrap();
            let (_, y) = find_from(grid, "Retry", warned + 1).unwrap();
            let row = grid.row_text(y);
            let byte = row.find(label)?;
            Some((row[..byte].chars().count() as u16, y))
        };
        let fills = |app: &App, label: &str| {
            let grid = screen(app);
            button(&grid, label).map(|(x, y)| grid.cell(x, y).style.bg)
        };
        let filled = app.view.theme.button;
        assert_eq!(fills(&app, "Open in Doc"), Some(filled), "reply: {reply}");
        assert_ne!(fills(&app, "Retry"), Some(filled), "reply: {reply}");
        let grid = screen(&app);
        let text = grid.text();
        assert!(text.contains("Look in the document first"), "{text}");
        // One on this card, and one on the other person's.
        assert_eq!(text.matches("Open in Doc").count(), 2, "{text}");
        let (x, y) = find(&grid, "May have been posted");
        assert_eq!(grid.cell(x, y).style.fg, app.view.theme.error);
        let head = if reply {
            "Yours: 1 posted \u{b7} 1 draft"
        } else {
            "Yours: 0 posted \u{b7} 1 unsure \u{b7} 1 draft"
        };
        assert!(text.contains(head), "{text}");

        app.system_browser = Vec::new();
        let (x, y) = button(&screen(&app), "Open in Doc").unwrap();
        click(&mut app, x + 1, y);
        assert_eq!(app.clipboard, LINK);
        assert!(app.remote.posts.is_empty());

        // The doc is read still, and only its link isn't known: Retry posts it.
        for its in app.remote.docs.values_mut() {
            its.link.clear();
        }
        assert_eq!(fills(&app, "Open in Doc"), None, "reply: {reply}");
        assert_ne!(fills(&app, "Retry"), Some(filled), "reply: {reply}");
        assert!(screen(&app).text().contains("Look in the document first"));
        let (x, y) = button(&screen(&app), "Retry").unwrap();
        click(&mut app, x + 1, y);
        assert_eq!(app.remote.posts.len(), 1, "reply: {reply}");
    }
}

/// Comments taken in by a tick with nothing else changed are drawn, and until a window has
/// shown them a press on what it still shows does nothing, though a comment of the same number
/// and place is there: with the frame not drawn yet, and with it drawn and its client not yet
/// saying it's on the screen. Then a press takes (codex-review).
#[test]
fn a_press_on_a_card_waits_until_its_set_is_shown() {
    for served in [false, true] {
        let (dir, mut app) = held_posts(&["Draft A"]);
        let (x, y) = find(&screen(&app), "Post to Doc");
        let mark = app.tick_mark();
        app.tick();
        assert_eq!(app.tick_mark(), mark, "an idle tick draws nothing");
        elsewhere(&dir, |threads| {
            let its = threads.iter_mut().find(|t| t.text == "Draft A").unwrap();
            its.text = "Draft B".to_string();
            its.at += 1000;
        });
        app.client_windows = served;
        app.route.hold_picture = served;
        app.tick();
        assert_ne!(app.tick_mark(), mark, "the new cards are drawn");

        let nothing = |app: &App| {
            assert!(app.remote.posts.is_empty(), "served: {served}");
            assert_eq!(state_of(app, "Draft B"), Some(Sent::Draft));
            if app.route.enabled() {
                assert!(
                    edit_notice(app).contains("Comments changed"),
                    "{}",
                    edit_notice(app)
                );
            } else {
                assert!(app.wants_frame());
            }
        };
        click(&mut app, x + 1, y);
        nothing(&app);
        let grid = screen(&app);
        assert_eq!(find(&grid, "Post to Doc"), (x, y), "laid out alike");
        if served {
            click(&mut app, x + 1, y);
            nothing(&app);
            let number = app.view.draws.borrow().number();
            app.draw_shown(app.views.current, number);
            app.route.present_picture();
        }
        click(&mut app, x + 1, y);
        assert_eq!(app.remote.posts.len(), 1, "served: {served}");
        fs::write(dir.path().join("go"), "").unwrap();
        until(&mut app, "ended the post", |app| {
            app.remote.posts.is_empty()
        });
    }
}

/// Save Mine and Take Theirs are about the comments and the very file they were asked of. With
/// the file replaced once more, or an agent's reply here in between, nothing is moved and it's
/// asked afresh; the next answer does it, and has the reply (codex-review).
#[test]
fn whose_comments_is_asked_again_once_either_side_changed() {
    for answer in ["Save Mine", "Take Theirs"] {
        for replied in [false, true] {
            let on = format!("{answer}, replied: {replied}");
            let (dir, mut app) = commented(ASKED);
            app.tick();
            replaced(&dir, &app);
            let id = app.threads[0].id;
            app.thread_hit(super::ThreadHit::Resolve(id));
            assert_eq!(asked_title(&app).as_deref(), Some(WHOSE), "{on}");
            let file = dir.path().join(".cellix/threads.json");
            if replied {
                let (found, _found) = std::sync::mpsc::channel();
                app.serve(super::Request::Reply {
                    id,
                    author: "Claude".into(),
                    text: "Said meanwhile".into(),
                    found,
                });
            } else {
                let text = fs::read_to_string(&file).unwrap();
                fs::write(&file, text.replace("Another set's", "A third set's")).unwrap();
            }
            let there = fs::read(&file).unwrap();
            app.press_button(answer);
            assert_eq!(asked_title(&app).as_deref(), Some(WHOSE), "{on}");
            let detail = &app.asking.as_ref().unwrap().detail;
            assert!(detail.starts_with("This changed since"), "{on}: {detail}");
            assert_eq!(fs::read(&file).unwrap(), there, "{on}");
            assert_eq!(texts(&app), [ASKED], "{on}");
            let beside = |name: &str| dir.path().join(format!(".cellix/threads.{name}.json"));
            assert!(!beside("theirs-1").exists(), "{on}");
            // The one they were in from the start, and no second.
            assert!(
                beside("mine-1").exists() && !beside("mine-2").exists(),
                "{on}"
            );

            app.press_button(answer);
            assert!(app.asking.is_none(), "{on}");
            let mine = if answer == "Save Mine" {
                fs::read_to_string(&file).unwrap()
            } else {
                fs::read_to_string(dir.path().join(".cellix/threads.mine-1.json")).unwrap()
            };
            assert_eq!(mine.contains("Said meanwhile"), replied, "{on}: {mine}");
        }
    }
}

/// Take Theirs lets go of the comments here only with their copy still where it's said to be:
/// taken away once it was made, nothing changes and it's asked again (codex-review).
#[test]
fn take_theirs_changes_nothing_once_the_copy_is_gone() {
    let (dir, mut app) = commented(ASKED);
    app.tick();
    replaced(&dir, &app);
    app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
    let buttons = app.asking.take().unwrap().buttons;
    let asked = buttons.into_iter().find_map(|(_, choice)| match choice {
        super::Choice::TakeTheirs(asked) => Some(asked),
        _ => None,
    });
    let (theirs, file) = cellix_review::threads::read(dir.path());
    let kept = cellix_review::threads::keep_beside(dir.path(), &app.threads).unwrap();
    fs::remove_file(dir.path().join(&kept.name)).unwrap();
    app.take_theirs_over(&asked.unwrap(), theirs.unwrap(), file, Ok(kept));
    assert_eq!(texts(&app), [ASKED]);
    assert_eq!(asked_title(&app).as_deref(), Some(WHOSE));

    app.press_button("Take Theirs");
    assert!(app.asking.is_none());
    assert_ne!(texts(&app), [ASKED]);
    assert!(dir.path().join(".cellix/threads.mine-1.json").exists());
}

/// A save tried again that works answers the question by itself: it closes, and an answer
/// given before that's seen moves nothing, whatever is at that name by then (codex-review).
#[test]
fn whose_comments_isnt_asked_any_more_once_they_are_saved() {
    for ticked in [true, false] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        replaced(&dir, &app);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        let file = dir.path().join(".cellix/threads.json");
        fs::remove_file(&file).unwrap();
        if ticked {
            app.tick();
        } else {
            app.press_button("Save Mine");
        }
        assert!(app.asking.is_none(), "ticked: {ticked}");
        assert!(app.threads_unsaved.borrow().is_none());
        assert_eq!(in_file(&dir), [ASKED]);
        assert!(!dir.path().join(".cellix/threads.theirs-1.json").exists());
    }
}

/// What a run left in `.cellix` of comments that couldn't be saved: the copies and markers.
fn left_beside(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = (fs::read_dir(dir.path().join(".cellix")).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("threads.mine-"))
        .collect();
    names.sort_unstable();
    names
}

/// A refused save puts the comments in a file of their own at once, before the question is up,
/// and names it there and in the status. Later changes go to the same file, nothing is written
/// while nothing changed, and it's enough for a server to end: the first signal ends it.
#[test]
fn comments_that_cant_be_saved_are_kept_in_a_file_of_their_own_at_once() {
    for there in ["theirs", "{ nope", "a folder"] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        let file = dir.path().join(".cellix/threads.json");
        match there {
            "theirs" => {
                replaced(&dir, &app);
            }
            "a folder" => {
                fs::remove_file(&file).unwrap();
                fs::create_dir(&file).unwrap();
            }
            _ => fs::write(&file, there).unwrap(),
        }
        let id = app.threads[0].id;
        app.thread_hit(super::ThreadHit::Resolve(id));
        let copy = dir.path().join(".cellix/threads.mine-1.json");
        let words = |app: &App| serde_json::to_vec_pretty(&app.threads).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), words(&app), "{there}");
        let said = app.message.borrow().to_string();
        assert!(
            said.contains("kept in .cellix/threads.mine-1.json"),
            "{said}"
        );
        if there != "a folder" {
            let detail = app.asking.as_ref().unwrap().detail.clone();
            assert!(detail.contains(".cellix/threads.mine-1.json"), "{detail}");
            app.press_button("Cancel");
        }
        let stamp = || {
            let its = fs::metadata(&copy).unwrap();
            (its.modified().unwrap(), its.len())
        };
        let was = stamp();
        for _ in 0..3 {
            app.tick();
        }
        assert_eq!(stamp(), was, "{there}: written with nothing changed");
        assert!(!app.holds_unkept(), "{there}: a server would stay");
        app.finish_said().unwrap();
        answered(&mut app, ASKED, "Said meanwhile");
        assert_eq!(fs::read(&copy).unwrap(), words(&app), "{there}");
        assert_eq!(left_beside(&dir).len(), 2, "{there}");
    }
}

/// Either answer leaves the right files: Save Mine none of the copy, Take Theirs that one copy
/// alone, and nothing for the next open to tell.
#[test]
fn an_answer_leaves_no_second_copy_and_nothing_to_tell() {
    for answer in ["Save Mine", "Take Theirs"] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        replaced(&dir, &app);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        assert_eq!(left_beside(&dir).len(), 2);
        app.press_button(answer);
        let left: &[&str] = if answer == "Save Mine" {
            &[]
        } else {
            &["threads.mine-1.json"]
        };
        assert_eq!(left_beside(&dir), left, "{answer}");
        drop(app);
        let mut again = App::new(dir.path().to_path_buf(), (210, 46));
        again.restore_state();
        again.tick();
        assert_eq!(asked_title(&again), None, "{answer}");
    }
}

/// The words over the comments, in the pane's own columns, rows joined and spaces evened out.
fn over_the_comments(app: &App, first: &str) -> String {
    let grid = screen(app);
    let (x, top) = find(&grid, first);
    let rows = (top..grid.height()).map(|y| {
        let row: String = grid.row_text(y).chars().skip(x as usize).collect();
        row.trim_end_matches(|c: char| !c.is_ascii() || c == ' ')
            .to_string()
    });
    let rows: Vec<String> = rows.take_while(|row| !row.trim().is_empty()).collect();
    let words = rows.join(" ");
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// While the comments aren't saved the pane names the file that has them, whole at 64 columns
/// too, for each thing in their way; with no such file to be had nothing says there's one
/// (the ui-expert on #352).
#[cfg(unix)]
#[test]
fn the_pane_names_the_file_unsaved_comments_are_kept_in() {
    use std::os::unix::fs::PermissionsExt;
    const KEPT: &str = "Yours are kept in .cellix/threads.mine-1.json.";
    for (cols, rows) in [(210, 46), (64, 40)] {
        for (there, first, why) in [
            (
                "changed",
                "Choose whose",
                "Another program changed the comments file.",
            ),
            (
                "unread",
                "Press Save Mine",
                "The comments file can't be read.",
            ),
            ("a folder", "Move .cellix", "It isn't a file."),
        ] {
            for had in [true, false] {
                let on = format!("{there}, {cols} columns, a copy: {had}");
                let (dir, mut app) = commented(ASKED);
                app.handle(Event::Resize(cols, rows));
                show_comments(&mut app);
                app.tick();
                let folder = dir.path().join(".cellix");
                let file = folder.join("threads.json");
                match there {
                    "changed" => drop(replaced(&dir, &app)),
                    "unread" => fs::write(&file, "{ nope").unwrap(),
                    _ => {
                        fs::remove_file(&file).unwrap();
                        fs::create_dir(&file).unwrap();
                    }
                }
                let mode = |mode| {
                    fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
                };
                mode(if had { 0o700 } else { 0o500 });
                app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
                if asked_title(&app).is_some() {
                    app.press_button("Cancel");
                }
                let over = over_the_comments(&app, first);
                let all = screen(&app).text();
                let said = app.message.borrow().to_string();
                mode(0o700);
                assert!(over.contains(why), "{on}: {over}");
                assert_eq!(over.contains(&format!("{why} {KEPT}")), had, "{on}: {over}");
                assert_eq!(left_beside(&dir).is_empty(), !had, "{on}");
                if !had {
                    for words in [&all, &said] {
                        assert!(!words.contains("threads.mine-"), "{on}: {words}");
                        assert!(!words.contains("kept in ."), "{on}: {words}");
                    }
                }
            }
        }
    }
}

/// The question about comments left in a file says that the file stays, and its button that it
/// only stops asking, both whole at 64 columns: "Dismiss" read as if it threw them away (the
/// ui-expert on #352).
#[test]
fn the_question_of_comments_left_says_the_file_stays() {
    let (dir, mut app) = commented(ASKED);
    app.tick();
    replaced(&dir, &app);
    app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
    drop(app);
    for size in [(210, 46), (64, 40)] {
        let mut app = App::new(dir.path().to_path_buf(), size);
        app.restore_state();
        app.tick();
        assert_eq!(asked_title(&app).as_deref(), Some(LEFT));
        let grid = screen(&app);
        let words = over_the_comments(&app, "They couldn't be saved");
        assert!(words.contains("The file stays either way."), "{words}");
        for button in ["Not Now", "Don't Ask Again", "Open File"] {
            assert!(grid.text().contains(button), "{size:?}: {}", grid.text());
        }
        assert!(!grid.text().contains("Dismiss"), "{}", grid.text());
    }
    let copy = dir.path().join(".cellix/threads.mine-1.json");
    let was = fs::read(&copy).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (210, 46));
    app.restore_state();
    app.tick();
    app.press_button("Don't Ask Again");
    assert_eq!(left_beside(&dir), ["threads.mine-1.json"]);
    assert_eq!(fs::read(&copy).unwrap(), was);
}

/// With no file of their own to be had either, that's said with why, and a server stays for
/// them as it did; once it can be had they're in it.
#[cfg(unix)]
#[test]
fn comments_with_no_copy_to_be_had_are_said_and_stayed_for() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut app) = commented(ASKED);
    app.tick();
    replaced(&dir, &app);
    let folder = dir.path().join(".cellix");
    let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
    let said = app.message.borrow().to_string();
    let kept = (app.keep_state_said().is_ok(), app.finish_said().is_ok());
    let stays = app.holds_unkept();
    let detail = app.asking.as_ref().unwrap().detail.clone();
    mode(0o700);
    for words in [said, detail] {
        assert!(
            words.contains("couldn't be kept in another file either: "),
            "{words}"
        );
    }
    assert_eq!(kept, (false, false));
    assert!(stays);
    assert!(left_beside(&dir).is_empty());
    app.finish_said().unwrap();
    assert!(!app.holds_unkept());
    assert_eq!(left_beside(&dir).len(), 2);
}

/// A quit tries the copy at once, whatever came of it a moment ago: before it asks to lose the
/// comments, and again before it does (codex-review).
#[test]
fn a_quit_tries_the_copy_again_before_it_loses_the_comments() {
    for answered in [false, true] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        let _clock = app.stop_clock();
        blocked(&dir);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        if answered {
            app.run(Command::Quit);
            assert_eq!(asked_title(&app).as_deref(), Some(LOSING));
        }
        unblocked(&dir);
        let file = dir.path().join(".cellix/threads.json");
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        if answered {
            app.press_button("Quit Anyway");
        } else {
            app.run(Command::Quit);
        }
        assert!(app.quit, "answered: {answered}: {:?}", asked_title(&app));
        let copy = fs::read(dir.path().join(".cellix/threads.mine-1.json")).unwrap();
        assert_eq!(copy, serde_json::to_vec_pretty(&app.threads).unwrap());
        assert_eq!(left_beside(&dir).len(), 2);
    }
}

/// Where the copy is another file by now, the status and the question name that one, and the
/// failure it follows is gone from both (codex-review).
#[test]
fn the_copys_name_on_the_screen_is_the_one_there_is() {
    let (dir, mut app) = commented(ASKED);
    app.tick();
    replaced(&dir, &app);
    app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
    fs::remove_file(dir.path().join(".cellix/threads.mine-1.open")).unwrap();
    app.tick();
    let said = app.message.borrow().to_string();
    let detail = app.asking.as_ref().unwrap().detail.clone();
    for words in [said, detail] {
        assert!(words.contains("threads.mine-2.json"), "{words}");
        assert!(!words.contains("threads.mine-1.json"), "{words}");
    }
}

/// With the comments file in the way for another reason than the question was asked for, and
/// no copy to be had, the question isn't left promising the old one: it's asked anew where
/// there's something to answer, and gone where there isn't (codex-review).
#[cfg(unix)]
#[test]
fn a_question_about_the_comments_never_outlives_its_reason() {
    use std::os::unix::fs::PermissionsExt;
    for (on, mode, asked) in [
        ("unreadable", 0o500, Some(ASIDE)),
        ("a folder", 0o500, None),
        ("out of reach", 0o000, None),
    ] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        replaced(&dir, &app);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        assert_eq!(asked_title(&app).as_deref(), Some(WHOSE), "{on}");
        let folder = dir.path().join(".cellix");
        let file = folder.join("threads.json");
        for name in ["threads.mine-1.json", "threads.mine-1.open"] {
            fs::remove_file(folder.join(name)).unwrap();
        }
        match on {
            "unreadable" => fs::write(&file, "{ nope").unwrap(),
            "a folder" => {
                fs::remove_file(&file).unwrap();
                fs::create_dir(&file).unwrap();
            }
            _ => {}
        }
        let set = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        set(mode);
        app.tick();
        let title = asked_title(&app);
        let detail = app.asking.as_ref().map(|q| q.detail.clone());
        let stays = app.holds_unkept();
        set(0o700);
        assert_eq!(title.as_deref(), asked, "{on}");
        assert!(stays, "{on}");
        let said = app.message.borrow().to_string();
        for words in detail.into_iter().chain([said]) {
            assert!(
                words.contains("couldn't be kept in another file"),
                "{on}: {words}"
            );
            assert!(!words.contains("threads.mine-1.json"), "{on}: {words}");
        }
        assert!(
            app.threads[0].resolved && app.threads[0].text == ASKED,
            "{on}"
        );
    }
}

/// The file of their own the comments were in stays theirs once another set is taken in: saved
/// after all, but not known to be on disk, it's to be taken away later, and by then the
/// comments file has another program's. Neither that try nor a refused save of the new set
/// writes in it, and the next open tells of it (codex-review).
#[cfg(unix)]
#[test]
fn a_copy_of_the_comments_before_is_never_written_with_others() {
    use std::os::unix::fs::PermissionsExt;
    for refused in [false, true] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        let clock = app.stop_clock();
        replaced(&dir, &app);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        let folder = dir.path().join(".cellix");
        let copy = folder.join("threads.mine-1.json");
        let mine = fs::read(&copy).unwrap();
        // Files can be put in a folder that can't be read, which can't be synced.
        let set = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        fs::remove_file(folder.join("threads.json")).unwrap();
        set(0o300);
        app.tick();
        set(0o700);
        assert!(app.threads_unsaved.borrow().is_none(), "saved after all");
        assert_eq!(in_file(&dir), [ASKED]);
        assert_eq!(left_beside(&dir).len(), 2, "not known to be on disk");

        let theirs = replaced(&dir, &app);
        app.tick();
        assert_eq!(app.threads, theirs, "taken in");
        if refused {
            replaced(&dir, &app);
            app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
            assert!(app.threads_unsaved.borrow().is_some());
            assert_eq!(left_beside(&dir).len(), 4, "a pair of its own");
        }
        clock.advance(super::ASIDE_AGAIN);
        app.tick();
        assert_eq!(fs::read(&copy).unwrap(), mine, "refused: {refused}");
        drop(app);
        let mut again = App::new(dir.path().to_path_buf(), (210, 46));
        again.restore_state();
        again.tick();
        assert_eq!(asked_title(&again).as_deref(), Some(LEFT));
        let detail = &again.asking.as_ref().unwrap().detail;
        assert!(detail.contains("threads.mine-1.json"), "{detail}");
        assert_eq!(fs::read(&copy).unwrap(), mine);
    }
}

const LEFT: &str = "Open your comments from last time?";

/// The copies' file in front of this window, if it is.
fn left_in_front(app: &mut App) -> bool {
    let shown = app.editor_mut().and_then(|e| e.buffer.path());
    shown.is_some_and(|path| path.ends_with("threads.mine-1.json"))
}

/// Open File puts the file in front of the window that answers, over the tab that was there,
/// with what's in the file now, and only then is it told: what isn't a file by the press is
/// left, and told of at the next open (codex-review).
#[cfg(unix)]
#[test]
fn comments_left_in_a_file_open_in_front_of_who_answers() {
    for on in [
        "a tab in front",
        "the other window",
        "a stale tab",
        "a tab with edits",
        "a pipe",
    ] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        replaced(&dir, &app);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        drop(app);
        let copy = dir.path().join(".cellix/threads.mine-1.json");
        let words = fs::read_to_string(&copy).unwrap();

        let mut app = App::new(dir.path().to_path_buf(), (210, 46));
        if ["a stale tab", "a tab with edits"].contains(&on) {
            fs::write(&copy, "[]").unwrap();
            app.open(&copy).unwrap();
            if on == "a tab with edits" {
                typed(&mut app, "Mine ");
            }
            fs::write(&copy, &words).unwrap();
        }
        app.open(&dir.path().join("plan.md")).unwrap();
        app.restore_state();
        app.ask_left_comments();
        assert_eq!(asked_title(&app).as_deref(), Some(LEFT), "{on}");
        let buttons = &app.asking.as_ref().unwrap().buttons;
        let open = buttons.iter().position(|(l, _)| *l == "Open File").unwrap();
        if on == "a pipe" {
            fs::remove_file(&copy).unwrap();
            let made = std::process::Command::new("mkfifo").arg(&copy).status();
            assert!(made.unwrap().success());
        }
        if on == "the other window" {
            // Each window with a pane of its own in front.
            app.panes = vec![app.panes[0]; 2];
            app.view.focus = 0;
            let other = app.add_view_sized((210, 46));
            app.with_view(other, |app| {
                app.view.focus = 1;
                app.answer(open).unwrap();
                assert!(left_in_front(app), "{on}");
            });
            assert!(!left_in_front(&mut app), "{on}: in the one that asked too");
        } else {
            app.answer(open).unwrap();
            assert_eq!(left_in_front(&mut app), on != "a pipe", "{on}");
        }
        let left = left_beside(&dir);
        if on == "a tab with edits" {
            assert!(app.editor_mut().unwrap().buffer.text().contains("Mine "));
        }
        if on == "a pipe" || on == "a tab with edits" {
            assert_eq!(left.len(), 2, "{on}");
            let said = app.message.borrow().to_string();
            assert!(said.starts_with("Could not open"), "{said}");
        } else {
            assert_eq!(left, ["threads.mine-1.json"], "{on}");
        }
        if on == "a stale tab" {
            assert_eq!(app.editor_mut().unwrap().buffer.text(), words);
        }
    }
}

/// The next open says where the comments are that the last run couldn't save, and goes on doing
/// so, each time, until the person opens or dismisses them: not for being drawn or put off.
#[test]
fn comments_left_in_a_file_are_told_of_until_the_person_acts() {
    for answer in ["Open File", "Don't Ask Again"] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        replaced(&dir, &app);
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        let open = || {
            let mut app = App::new(dir.path().to_path_buf(), (210, 46));
            app.restore_state();
            app.tick();
            app
        };
        let beside = open();
        assert_eq!(asked_title(&beside), None, "another window has them still");
        drop(beside);
        drop(app);

        for _ in 0..2 {
            let mut again = open();
            assert_eq!(asked_title(&again).as_deref(), Some(LEFT));
            let detail = &again.asking.as_ref().unwrap().detail;
            assert!(detail.contains(".cellix/threads.mine-1.json"), "{detail}");
            screen(&again);
            again.press_button("Not Now");
            again.tick();
            assert_eq!(asked_title(&again), None, "asked twice in one run");
            assert_eq!(left_beside(&dir).len(), 2);
        }
        let mut again = open();
        again.press_button(answer);
        assert_eq!(left_beside(&dir), ["threads.mine-1.json"], "{answer}");
        let shown = again
            .editor_mut()
            .and_then(|e| e.buffer.path().map(Path::to_path_buf));
        let shown = shown.is_some_and(|path| path.ends_with("threads.mine-1.json"));
        assert_eq!(shown, answer == "Open File");
        drop(again);
        assert_eq!(asked_title(&open()), None, "{answer}");
    }
}

/// A folder in the comments file's place is the person's to move: nothing offers to, it's said
/// what's in the way, and a quit asks the plain way (claude-1).
#[test]
fn a_folder_in_the_comments_place_is_never_moved() {
    for quits in [false, true] {
        let (dir, mut app) = commented(ASKED);
        app.tick();
        let file = dir.path().join(".cellix/threads.json");
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
        assert_eq!(asked_title(&app), None);
        let said = app.message.borrow().to_string();
        let first = "Move .cellix/threads.json away: your comments aren't saved.";
        assert!(said.starts_with(first), "{said}");
        let text = screen(&app).text();
        assert!(text.contains("your comments aren't saved."), "{text}");
        assert!(
            !text.contains("Choose\u{2026}") && !text.contains("Save Mine"),
            "{text}"
        );
        if !quits {
            fs::remove_dir(&file).unwrap();
            app.tick();
            assert_eq!(in_file(&dir), [ASKED]);
            assert!(left_beside(&dir).is_empty());
            continue;
        }
        // With no copy of them either, a quit asks; with one, nothing would be lost.
        let copy = dir.path().join(".cellix/threads.mine-1.json");
        fs::write(&copy, "somebody else's").unwrap();
        app.run(Command::Quit);
        assert!(app.quit, "{:?}", asked_title(&app));
        assert_eq!(fs::read_to_string(&copy).unwrap(), "somebody else's");
        let next = fs::read(dir.path().join(".cellix/threads.mine-2.json")).unwrap();
        assert!(app.threads[0].resolved);
        assert_eq!(next, serde_json::to_vec_pretty(&app.threads).unwrap());
        assert!(file.is_dir());
    }
}

/// A reply, or changed words, written on a comment that's deleted before they're sent aren't
/// lost with it: they stay in the box, as a new comment on the same words, and the next Enter
/// keeps that.
#[test]
fn words_written_on_a_comment_that_went_stay_in_the_box() {
    use super::ThreadHit;
    for hit in [ThreadHit::Reply, ThreadHit::Edit] {
        let (_dir, mut app) = commented(ASKED);
        let id = app.threads[0].id;
        let quote = app.threads[0].quote.clone();
        if app.route.enabled() {
            numbered_card(
                &mut app,
                id,
                if matches!(hit(id), ThreadHit::Reply(_)) {
                    "Reply"
                } else {
                    "Edit"
                },
            );
        } else {
            app.thread_hit(hit(id));
        }
        app.handle(Event::Key(KeyEvent::ctrl('a')));
        typed(&mut app, "Half written");
        app.threads.clear();
        app.save_threads();
        key(&mut app, Key::Enter);
        assert!(app.threads.is_empty());
        assert_detached(&app);
        let said = edit_notice(&app);
        assert!(said.contains("Your words are still here"), "{said}");
        key(&mut app, Key::Enter);
        assert_eq!(texts(&app), ["Half written"]);
        assert_eq!(app.threads[0].quote, quote);
    }
}

/// How the question is answered: its button pressed, its letter where it has one, or the arrows
/// and Enter.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Answered {
    Press,
    Letter,
    Arrows,
}

/// Answers the question that's up as a person does, once it has stood in view.
fn answer_whose(app: &mut App, how: Answered, answer: &str) {
    let seen = |app: &App| {
        screen(app);
        app.dialog_stood();
    };
    match how {
        Answered::Press => app.press_button(answer),
        Answered::Letter => {
            seen(app);
            typed(app, &answer[..1].to_lowercase());
            // No letter answers with what puts another file in a file's place.
            if answer != "Cancel" {
                assert!(app.asking.is_some(), "a letter answered {answer}");
                return answer_whose(app, Answered::Arrows, answer);
            }
        }
        Answered::Arrows => {
            let buttons = &app.asking.as_ref().unwrap().buttons;
            let at = buttons.iter().position(|(label, _)| *label == answer);
            for _ in 0..at.expect("no such answer") {
                screen(app);
                key(app, Key::Right);
            }
            seen(app);
            key(app, Key::Enter);
        }
    }
    assert!(app.asking.is_none(), "{how:?} {answer}: still asked");
}

/// Every answer does what it says from each way the question comes: after the person's own act,
/// at a quit, and by Choose at the top of Comments; by a press, and the arrows. A letter gives
/// Cancel alone, as in every question whose answer writes over something.
/// Both Save Mine and Take Theirs keep everyone's comments: those not chosen are in a file of
/// their own, named, and one that can't be read is put aside whole. Cancel changes nothing.
#[test]
fn whose_comments_are_kept_is_the_persons_choice_and_none_are_lost() {
    let answers = [
        ("theirs", "Save Mine"),
        ("theirs", "Take Theirs"),
        ("theirs", "Cancel"),
        ("{ nope", "Save Mine"),
        ("{ nope", "Cancel"),
    ];
    for way in ["own act", "quit", "choose"] {
        for how in [Answered::Press, Answered::Letter, Answered::Arrows] {
            for (there, answer) in answers {
                let on = format!("{way}, {how:?}, {there}, {answer}");
                let (dir, mut app) = commented(ASKED);
                app.tick();
                let theirs = replaced(&dir, &app);
                let file = dir.path().join(".cellix/threads.json");
                if there != "theirs" {
                    fs::write(&file, there).unwrap();
                }
                let was = fs::read(&file).unwrap();
                app.thread_hit(super::ThreadHit::Resolve(app.threads[0].id));
                let asked = if there == "theirs" { WHOSE } else { ASIDE };
                if way != "own act" {
                    app.press_button("Cancel");
                    if way == "quit" {
                        app.run(Command::Quit);
                    } else {
                        app.dock.show_comments();
                        let button = if there == "theirs" {
                            "Choose\u{2026}"
                        } else {
                            "Save Mine\u{2026}"
                        };
                        let (x, y) = find(&screen(&app), button);
                        click(&mut app, x, y);
                    }
                }
                assert_eq!(asked_title(&app).as_deref(), Some(asked), "{on}");
                answer_whose(&mut app, how, answer);
                assert!(!app.quit, "{on}");

                let said = app.message.borrow().to_string();
                let beside = |name: &str| {
                    assert!(said.contains(name), "{on}: {said}");
                    fs::read(dir.path().join(name)).unwrap()
                };
                match answer {
                    "Save Mine" => {
                        assert_eq!(in_file(&dir), [ASKED], "{on}");
                        assert!(app.threads[0].resolved, "{on}");
                        assert_eq!(beside(".cellix/threads.theirs-1.json"), was, "{on}");
                    }
                    "Take Theirs" => {
                        assert_eq!(app.threads, theirs, "{on}");
                        assert_eq!(fs::read(&file).unwrap(), was, "{on}");
                        let mine = beside(".cellix/threads.mine-1.json");
                        let mine: Vec<cellix_review::threads::Thread> =
                            serde_json::from_slice(&mine).unwrap();
                        assert!(mine[0].text == ASKED && mine[0].resolved, "{on}");
                    }
                    _ => {
                        assert_eq!(fs::read(&file).unwrap(), was, "{on}");
                        assert!(app.threads[0].text == ASKED && app.threads[0].resolved);
                        assert!(app.threads_unsaved.borrow().is_some(), "{on}");
                    }
                }
                // Saved is saved, and what isn't is asked about again.
                app.run(Command::Quit);
                assert_eq!(
                    app.quit,
                    answer != "Cancel",
                    "{on}: {:?}",
                    asked_title(&app)
                );
            }
        }
    }
}

/// A runner's display name alone cannot identify the row Remove belongs to.
#[test]
fn remove_agent_only_removes_the_selected_runner_when_names_match() {
    let (_dir, mut app) = project();
    for command in ["codex-dev", "codex-other"] {
        app.settings.agents.push(crate::settings::CustomAgent {
            name: "Quick".into(),
            command: command.into(),
            like: "codex".into(),
        });
    }
    show_integrations(&mut app);
    scroll_agents(&mut app, 50);
    let at = agent_controls(&app)
        .into_iter()
        .find(|(_, c)| *c == crate::settings_page::Control::RemoveAgent(1))
        .unwrap()
        .0;
    click(&mut app, at.x + 1, at.y);
    assert!(screen(&app).text().contains("Remove Quick?"));
    app.press_button("Remove");
    assert_eq!(app.settings.agents.len(), 1);
    assert_eq!(app.settings.agents[0].command, "codex-dev");
}
