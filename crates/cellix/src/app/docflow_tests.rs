//! The way a comment on a document goes: written beside its words, delivered to the agent,
//! answered, followed as the words change, and settled. Driven as a person would, through the
//! App's input and the Grid it draws, with stand-in agents that write down what they hear.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use cellix_agent::Request;

use super::App;

/// How long a test waits for a stand-in to hear something, on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(120);

fn page(text: &str) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&path).unwrap();
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn mouse(kind: MouseKind, x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: x as f32,
        fine_y: y as f32 + 0.5,
        mods: Mods::default(),
    })
}

fn click(app: &mut App, x: u16, y: u16) {
    app.handle(mouse(MouseKind::Left, x, y));
    app.handle(mouse(MouseKind::Up, x, y));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
}

fn enter(app: &mut App) {
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
}

/// Where `text` first shows on the screen, as its column and row.
fn find(grid: &Grid, text: &str) -> (u16, u16) {
    for y in 0..grid.height() {
        if let Some(i) = grid.row_text(y).find(text) {
            return (grid.row_text(y)[..i].chars().count() as u16, y);
        }
    }
    panic!("{text:?} not on screen:\n{}", grid.text());
}

/// Selects a word on the page, as a double click picks one to comment on. The selection is
/// set rather than clicked: a second press counts as a double click only inside
/// `MULTI_CLICK`, and under the whole suite on a loaded machine the gap once stretched past
/// it, so the comment quoted the line instead of the word.
fn select_word(app: &mut App, word: &str) {
    let editor = app.editor_mut().expect("a file in front");
    let text = editor.buffer.text();
    let start = text[..text.find(word).expect("the word in the file")]
        .chars()
        .count();
    editor.selections.set_single(cellix_core::Selection {
        anchor: start,
        head: start + word.chars().count(),
        goal: None,
    });
}

/// Comments on the word, as Alt+C and typing do.
fn comment(app: &mut App, word: &str, text: &str) {
    select_word(app, word);
    app.run(Command::AddComment);
    typed(app, text);
    enter(app);
}

/// Starts a stand-in agent named `name` in the side pane, which writes what it's sent to
/// `log` in the project, and waits until it's ready.
fn stand_in(app: &mut App, name: &str, log: &str) {
    let script = format!("printf ready; cat > {log}");
    let argv = ["sh".to_string(), "-c".to_string(), script];
    let root = app.workspace.root().to_path_buf();
    app.start_session(name, &argv, &[], &root);
    let deadline = Instant::now() + PATIENCE;
    while !screen(app).text().contains("ready") {
        assert!(Instant::now() < deadline, "{name} never started");
        app.poll();
        app.fit_dock();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What the stand-in wrote down, once it has `want`.
fn heard(app: &mut App, log: &Path, want: &str) -> String {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let text = fs::read_to_string(log).unwrap_or_default();
        if text.contains(want) {
            return text;
        }
        assert!(Instant::now() < deadline, "it never heard {want:?}: {text}");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Presses the first place on screen that says `words`.
fn press(app: &mut App, words: &str) {
    let (x, y) = find(&screen(app), words);
    click(app, x + 1, y);
}

/// Presses a card's button: `words` on its row of buttons, Send, Reply and Resolve, and not
/// where a card's words name it; else in the menu its "⋯" opens.
fn press_button(app: &mut App, words: &str) {
    let grid = screen(app);
    // A row of buttons has Reply or Resolve; the hint over them names Send too.
    let deck = |row: &str| row.contains("Resolve") || row.contains(" Reply ");
    let y = (0..grid.height()).find(|y| {
        let row = grid.row_text(*y);
        row.contains(words) && deck(&row)
    });
    if let Some(y) = y {
        let row = grid.row_text(y);
        let x = row[..row.find(words).unwrap()].chars().count() as u16;
        click(app, x + 1, y);
        return;
    }
    let y = (0..grid.height())
        .find(|y| {
            let row = grid.row_text(*y);
            deck(&row) && row.contains('\u{22ef}')
        })
        .unwrap_or_else(|| panic!("no button {words:?}:\n{}", grid.text()));
    let row = grid.row_text(y);
    let more = row[..row.find('\u{22ef}').unwrap()].chars().count() as u16;
    click(app, more, y);
    let grid = screen(app);
    let (x, y) = (y..grid.height())
        .find_map(|at| {
            let text = grid.row_text(at);
            text.find(words)
                .map(|i| (text[..i].chars().count() as u16, at))
        })
        .unwrap_or_else(|| panic!("no {words:?} in the menu:\n{}", grid.text()));
    click(app, x + 1, y);
}

/// With two agents in the side pane, what's sent goes to the one in front, and the card
/// waiting on its answer names that one: it named the first agent while the one in front
/// was asked.
#[test]
fn a_comment_waits_on_the_agent_it_was_sent_to() {
    let (dir, mut app) = page("The cache goes first.\n");
    stand_in(&mut app, "Codex", "codex.txt");
    stand_in(&mut app, "Claude Code", "claude.txt");
    comment(&mut app, "cache", "Why first?");
    app.dock.show_comments();
    press_button(&mut app, "Send to Claude Code");
    let said = heard(&mut app, &dir.path().join("claude.txt"), "Why first?");
    assert!(said.contains("cellix reply"), "{said}");
    let codex = fs::read_to_string(dir.path().join("codex.txt")).unwrap_or_default();
    assert!(codex.is_empty(), "the one behind heard it: {codex}");
    let text = screen(&app).text();
    assert!(text.contains("Waiting for Claude Code…"), "{text}");
    assert!(!text.contains("Waiting for Codex"), "{text}");
}

/// What the prompt hook would take now: the threads no agent has had, as JSON.
fn take_threads(app: &mut App) -> String {
    let (sender, answer) = std::sync::mpsc::channel();
    app.serve(Request::TakeThreads(sender));
    answer.recv().unwrap()
}

/// Send Comments to Agent sends a document's comments, which are threads, and not only
/// the review's comments on code: on a page it said there were none to send. They go in one
/// message, each with how to answer it, and are told, so the prompt hook doesn't send them
/// again and their cards wait on the agent.
#[test]
fn sending_comments_sends_a_documents_comments_once() {
    let (dir, mut app) = page("The cache goes first.\n\nThen the tests run.\n");
    comment(&mut app, "cache", "Why first?");
    comment(&mut app, "tests", "Which tests?");
    stand_in(&mut app, "Claude Code", "heard.txt");
    app.dock.show_comments();
    let text = screen(&app).text();
    assert!(text.contains("Goes to Claude Code"), "{text}");
    app.run(Command::SendToAgent);
    let said = heard(&mut app, &dir.path().join("heard.txt"), "Which tests?");
    assert!(said.contains("Why first?"), "{said}");
    assert_eq!(said.matches("Answer in the document").count(), 2, "{said}");
    assert_eq!(said.lines().count(), 1, "one message: {said}");
    assert!(app.threads.iter().all(|t| t.told == Some(0)));
    let kept = cellix_review::threads::load(dir.path()).unwrap();
    assert!(kept.iter().all(|t| t.told == Some(0)), "{kept:?}");
    assert_eq!(take_threads(&mut app), "[]", "the hook has nothing to add");
    let text = screen(&app).text();
    assert!(text.contains("Waiting for Claude Code…"), "{text}");
    assert!(!text.contains("Goes to"), "{text}");
}

/// Inside Claude Code, sending a document's comments starts a turn, and the prompt hook
/// takes them: the mod counted only the review's comments on code, so none went.
#[test]
fn inside_claude_code_a_documents_comments_start_a_turn() {
    let (_dir, mut app) = page("The cache goes first.\n");
    app.view.in_pane = true;
    comment(&mut app, "cache", "Why first?");
    app.run(Command::SendToAgent);
    assert_eq!(
        app.take_outgoing_prompt().as_deref(),
        Some(super::SEND_PROMPT)
    );
    assert!(take_threads(&mut app).contains("Why first?"));
    // Ask Agent on a card starts one too, with that comment alone as its prompt: it started
    // one with Send's prompt, and the hook handed over every comment that waited.
    comment(&mut app, "goes", "And this?");
    comment(&mut app, "first", "Still waiting");
    app.dock.show_comments();
    let text = screen(&app).text();
    assert!(text.contains("Goes to Claude Code"), "{text}");
    let id = app
        .threads
        .iter()
        .find(|t| t.text == "And this?")
        .unwrap()
        .id;
    app.thread_hit(super::ThreadHit::Ask(id));
    let prompt = app.take_outgoing_prompt().expect("a turn for it");
    assert!(prompt.contains("And this?"), "{prompt}");
    assert!(prompt.contains("cellix reply"), "{prompt}");
    assert!(!prompt.contains("Still waiting"), "{prompt}");
    assert!(alone(&mut app, &prompt), "its prompt goes alone");
    assert!(take_threads(&mut app).contains("Still waiting"));
}

/// Whether the prompt hook, asking about `prompt`, is told it goes alone.
fn alone(app: &mut App, prompt: &str) -> bool {
    let (reply, answer) = std::sync::mpsc::channel();
    let key = cellix_agent::prompt_key(prompt);
    app.serve(Request::Alone { key, reply });
    answer.recv().unwrap()
}

/// Ask Agent on one comment's card hands the agent that comment and nothing else. It typed
/// the comment in, and the prompt hook then handed over every other comment that waited, so
/// the agent answered all of them. The others wait for the next ordinary prompt, or Send.
#[test]
fn ask_agent_on_one_card_sends_that_comment_alone() {
    let (dir, mut app) = page("The cache goes first.\n\nThen the tests run.\n");
    comment(&mut app, "cache", "Why first?");
    comment(&mut app, "tests", "Which tests?");
    stand_in(&mut app, "Claude Code", "heard.txt");
    app.dock.show_comments();
    let id = app
        .threads
        .iter()
        .find(|t| t.text == "Which tests?")
        .unwrap()
        .id;
    app.thread_hit(super::ThreadHit::Ask(id));
    let said = heard(&mut app, &dir.path().join("heard.txt"), "Which tests?");
    assert!(!said.contains("Why first?"), "{said}");
    // The hook, asking about the prompt the agent got, is told it goes alone, and only once.
    let prompt = said.trim_end_matches(['\r', '\n']);
    assert!(alone(&mut app, prompt), "{prompt}");
    assert!(
        !alone(&mut app, prompt),
        "a second prompt with its words is ordinary"
    );
    assert!(!alone(&mut app, "carry on"));
    // The other waits for the next ordinary prompt, and goes then.
    let waiting = app.threads.iter().find(|t| t.text == "Why first?").unwrap();
    assert!(waiting.waiting(), "{waiting:?}");
    let taken = take_threads(&mut app);
    assert!(taken.contains("Why first?"), "{taken}");
    assert!(!taken.contains("Which tests?"), "{taken}");
}

/// An agent's suggestion on a document, kept, is the person's comment, and goes to the
/// agent as theirs do. It stayed marked as told, so it never went.
#[test]
fn a_kept_suggestion_on_a_document_goes_to_the_agent() {
    let (_dir, mut app) = page("Our method is better on every benchmark.\n");
    let (made, number) = std::sync::mpsc::channel();
    app.serve(Request::Suggest {
        file: "note.md".into(),
        line: 1,
        kind: "Evidence".into(),
        quote: "every benchmark".into(),
        text: "Name the benchmarks.".into(),
        author: "Claude".into(),
        made,
    });
    number.recv().unwrap();
    app.run(Command::ShowComments);
    assert_eq!(
        take_threads(&mut app),
        "[]",
        "the agent's own, not sent back"
    );
    press(&mut app, "Keep");
    let text = screen(&app).text();
    assert!(text.contains("Goes to an agent"), "{text}");
    let taken = take_threads(&mut app);
    assert!(taken.contains("Name the benchmarks."), "{taken}");
}

/// Check My Review asks for a verdict on each comment, so each is told: the prompt hook
/// added the same comments to that prompt again, asking for a plain answer.
#[test]
fn check_my_review_hands_each_comment_over_once() {
    let (dir, mut app) = page("The cache goes first.\n");
    comment(&mut app, "cache", "Why first?");
    stand_in(&mut app, "Claude Code", "heard.txt");
    app.dock.show_comments();
    press(&mut app, "Check My Review");
    let said = heard(&mut app, &dir.path().join("heard.txt"), "Why first?");
    assert!(said.contains("Agree (<kind>)"), "{said}");
    assert_eq!(said.matches("Why first?").count(), 1, "{said}");
    assert_eq!(take_threads(&mut app), "[]", "nothing for the hook to add");
}

/// What waited for an agent to start, or for the mod to take it, is let go once the comments
/// became another set: it has the old words, and the numbers of comments that are others now.
/// It's said, and the agent that then gets ready is sent nothing (codex-review).
#[test]
fn nothing_written_of_the_comments_before_is_sent_after_they_changed() {
    for way in ["review", "ask", "inside"] {
        let (dir, mut app) = page("The cache goes first.\n");
        comment(&mut app, "cache", "Why first?");
        app.tick();
        let id = app.threads[0].id;
        app.view.in_pane = way == "inside";
        if way == "ask" {
            app.thread_hit(crate::threads::Hit::Ask(id));
        } else {
            app.run(Command::CheckReview);
        }
        let kept = dir.path().join(".cellix/threads.json");
        let mut theirs = cellix_review::threads::load(dir.path()).unwrap();
        theirs[0].text = "Another set's".to_string();
        theirs[0].at += 1000;
        // As one an agent was told of, so only what waited could send anything.
        theirs[0].told = Some(0);
        fs::write(&kept, serde_json::to_string(&theirs).unwrap()).unwrap();
        app.tick();
        assert_eq!(app.threads[0].text, "Another set's", "{way}");
        let said = app.message.borrow().to_string();
        assert_eq!(said, "The comments changed. Ask again.", "{way}");
        if way == "inside" {
            assert_eq!(app.take_outgoing_prompt(), None);
            continue;
        }

        stand_in(&mut app, "Claude Code", "heard.txt");
        let quiet = Duration::from_millis(1200);
        let deadline = Instant::now() + PATIENCE;
        while !app.dock.agent_mut().is_some_and(|s| s.settled(quiet)) {
            assert!(Instant::now() < deadline, "{way}: never ready");
            app.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        app.poll();
        app.dock.agent_mut().unwrap().send_line("The end").unwrap();
        let heard = heard(&mut app, &dir.path().join("heard.txt"), "The end");
        assert_eq!(heard.trim(), "The end", "{way}");
    }
}

/// A waiting card says how it reaches the agent, for each way there is: the hooks of
/// Claude Code, Codex and Gemini CLI hand comments over with a prompt, other agents' don't,
/// and with none here it waits for one.
#[test]
fn a_waiting_comment_says_how_it_reaches_the_agent() {
    let (_dir, mut app) = page("The cache goes first.\n");
    comment(&mut app, "cache", "Why first?");
    let text = screen(&app).text();
    assert!(text.contains("Goes to an agent"), "{text}");
    assert!(text.contains("starts one"), "{text}");
    stand_in(&mut app, "OpenCode", "heard.txt");
    app.dock.show_comments();
    let text = screen(&app).text();
    assert!(text.contains("OpenCode isn't"), "{text}");
    assert!(text.contains("sends it"), "{text}");
}

/// Presses `words` on the first row that also says `beside`, as a card's buttons do.
fn press_beside(app: &mut App, words: &str, beside: &str) {
    let grid = screen(app);
    let y = (0..grid.height())
        .find(|y| {
            let row = grid.row_text(*y);
            row.contains(words) && row.contains(beside)
        })
        .unwrap_or_else(|| panic!("no {words:?} beside {beside:?}:\n{}", grid.text()));
    let row = grid.row_text(y);
    let x = row[..row.find(words).unwrap()].chars().count() as u16;
    click(app, x + 1, y);
}

/// Where `text` first shows on the page, left of the side pane where it's open.
fn on_page(app: &App, grid: &Grid, text: &str) -> (u16, u16) {
    let pane = app.dock_area().map_or(grid.width(), |pane| pane.x);
    for y in 0..grid.height() {
        let row = grid.row_text(y);
        if let Some(i) = row.find(text) {
            let x = row[..i].chars().count() as u16;
            if x < pane {
                return (x, y);
            }
        }
    }
    panic!("{text:?} not on the page:\n{}", grid.text());
}

/// Drags over the page from where `from` starts to the end of `to`.
fn drag_over(app: &mut App, from: &str, to: &str) {
    let grid = screen(app);
    let (x, y) = on_page(app, &grid, from);
    let (end, end_y) = on_page(app, &grid, to);
    let end = end + to.chars().count() as u16;
    app.handle(mouse(MouseKind::Left, x, y));
    app.handle(mouse(MouseKind::Drag, end, end_y));
    app.handle(mouse(MouseKind::Up, end, end_y));
}

/// Whether the page marks `word` as words a comment is about.
fn marked(app: &App, word: &str) -> bool {
    let grid = screen(app);
    let (x, y) = on_page(app, &grid, word);
    grid.cell(x, y).style.bg == app.view.theme.tint
}

/// An agent changes the file on disk, and Cellix sees it on its next tick.
fn agent_writes(app: &mut App, dir: &TempDir, text: &str) {
    std::thread::sleep(Duration::from_millis(20));
    fs::write(dir.path().join("note.md"), text).unwrap();
    app.handle(Event::Tick);
}

/// Words selected over a hard-wrapped paragraph are the comment's, all of them: marked on
/// the page wherever they stand, quoted whole to an agent asked to check the review, and
/// replaced whole by a rewrite applied. The quote was their first line alone, so Apply put
/// the whole rewrite in place of that line and left the rest behind.
#[test]
fn a_comment_on_words_over_a_line_break_is_about_all_of_them() {
    let text =
        "# Plan\n\nThe cache goes first so that every read\nafter the start is warm and fast.\n";
    let (_dir, mut app) = page(text);
    // The page shows the line break as a space, so the words stand in one row.
    drag_over(&mut app, "every read", "warm");
    let selected = app.selected_text();
    assert_eq!(
        selected.as_deref(),
        Some("every read\nafter the start is warm")
    );
    app.run(Command::AddComment);
    typed(&mut app, "Warm how?");
    enter(&mut app);
    assert_eq!(app.threads[0].quote, "every read\nafter the start is warm");
    assert_eq!(app.threads[0].line, 3);
    // A click on the heading takes the selection off, so the mark shows.
    let (x, y) = on_page(&app, &screen(&app), "Plan");
    click(&mut app, x + 1, y);
    for word in ["every", "after the", "warm"] {
        assert!(marked(&app, word), "{word} isn't marked");
    }
    assert!(!marked(&app, "first"), "only what the comment is about");
    // The card quotes them as the page reads them.
    let text = screen(&app).text();
    assert!(text.contains("every read after"), "{text}");
    // Asked to check the review, the agent hears all of them.
    app.view.in_pane = true;
    press(&mut app, "Check My Review");
    let prompt = app.take_outgoing_prompt().expect("the check's prompt");
    assert!(
        prompt.contains("\"every read after the start is warm\""),
        "{prompt}"
    );
    // A rewrite applied takes the place of all of them.
    let id = app.threads[0].id;
    let (found, _) = std::sync::mpsc::channel();
    app.serve(Request::Reply {
        id,
        author: "Claude".into(),
        text: "Rewrite: every later read is warm".into(),
        found,
    });
    // Beside Accept Rewrite, as the three flow on a card this narrow.
    press_beside(&mut app, "Apply", "Accept Rewrite");
    assert_eq!(
        app.active_text().unwrap(),
        "# Plan\n\nThe cache goes first so that {~~every read\nafter the start is warm~>every later read is warm~~} and fast.\n"
    );
}

/// When an agent rewords what a comment is about, the card still quotes the words it was
/// made on and says they changed, and the page marks the words as they read now. Gone, the
/// card says so and nothing is marked; put back, it's as it was. The quote took the new
/// words, so the card showed words nobody had commented on, and when they went the card
/// said nothing and the page lost its mark.
#[test]
fn a_card_keeps_the_words_it_was_made_on_and_says_when_they_change() {
    let (dir, mut app) = page("The cache goes first.\n\nThe tests stay fast on every run.\n");
    drag_over(&mut app, "tests", "every");
    app.run(Command::AddComment);
    typed(&mut app, "Even on CI?");
    enter(&mut app);
    assert_eq!(app.threads[0].quote, "tests stay fast on every");
    agent_writes(
        &mut app,
        &dir,
        "The cache goes first.\n\nThe tests stay quick on every run.\n",
    );
    let (x, y) = on_page(&app, &screen(&app), "cache");
    click(&mut app, x + 1, y);
    let thread = &app.threads[0];
    assert_eq!(thread.quote, "tests stay fast on every", "as it was made");
    assert_eq!(thread.now, "tests stay quick on every");
    let text = screen(&app).text();
    assert!(text.contains(crate::threads::CHANGED_SINCE), "{text}");
    assert!(text.contains("tests stay fast on every"), "{text}");
    assert!(marked(&app, "quick"), "marked as they read now");
    // A click on the card goes to the words as they read now.
    press_beside(&mut app, "tests stay fast", "tests stay fast");
    assert_eq!(
        app.selected_text().as_deref(),
        Some("tests stay quick on every")
    );

    agent_writes(
        &mut app,
        &dir,
        "The cache goes first.\n\nNothing about that now.\n",
    );
    let (x, y) = on_page(&app, &screen(&app), "cache");
    click(&mut app, x + 1, y);
    let text = screen(&app).text();
    assert!(text.contains(crate::threads::WORDS_GONE), "{text}");
    assert!(app.threads[0].gone);
    assert!(!marked(&app, "Nothing"), "nothing to mark");

    agent_writes(
        &mut app,
        &dir,
        "The cache goes first.\n\nThe tests stay fast on every run.\n",
    );
    let text = screen(&app).text();
    assert!(!text.contains(crate::threads::WORDS_GONE), "{text}");
    assert!(!text.contains(crate::threads::CHANGED_SINCE), "{text}");
    assert!(marked(&app, "fast"));
}

/// Next Comment and Previous Comment go through the file's comments in the order their words
/// stand in, round at the ends: each selects its words, lights its card in the Comments pane,
/// which opens on it, and the status bar says which of how many. A press on a line's ◆ in
/// the page's margin opens the Comments on that line's comment; presses there did nothing.
/// Check My Review is in the palette too.
#[test]
fn next_comment_goes_through_the_files_comments_and_the_mark_opens_one() {
    let (_dir, mut app) = page("Alpha one here.\n\nBeta two here.\n\nGamma three here.\n");
    // Made out of the document's order, which is the order they're gone through in.
    comment(&mut app, "Gamma", "Third");
    comment(&mut app, "Alpha", "First");
    comment(&mut app, "Beta", "Second");
    let id = |app: &App, text: &str| app.threads.iter().find(|t| t.text == text).unwrap().id;
    let (x, y) = on_page(&app, &screen(&app), "Alpha");
    click(&mut app, x, y);
    app.dock.open = false;
    app.run(Command::NextComment);
    assert!(app.dock.open, "the pane opens on it");
    assert_eq!(app.lit_thread, Some(id(&app, "Second")));
    assert_eq!(app.selected_text().as_deref(), Some("Beta"));
    assert!(screen(&app).text().contains("Comment 2 of 3"));
    app.run(Command::NextComment);
    assert_eq!(app.selected_text().as_deref(), Some("Gamma"));
    assert!(screen(&app).text().contains("Comment 3 of 3"));
    app.run(Command::NextComment);
    assert_eq!(
        app.lit_thread,
        Some(id(&app, "First")),
        "round to the first"
    );
    assert!(screen(&app).text().contains("Comment 1 of 3"));
    app.run(Command::PreviousComment);
    assert_eq!(app.lit_thread, Some(id(&app, "Third")), "and back round");
    // The ◆ beside Beta's line, with the pane shut.
    app.dock.open = false;
    app.lit_thread = None;
    let grid = screen(&app);
    let (_, row) = on_page(&app, &grid, "Beta two");
    let line = grid.row_text(row);
    let mark = line[..line.find('◆').expect("a mark beside the line")]
        .chars()
        .count() as u16;
    click(&mut app, mark, row);
    assert!(app.dock.open);
    assert_eq!(app.dock.front, super::Front::Comments);
    assert_eq!(app.lit_thread, Some(id(&app, "Second")));
    assert_eq!(app.selected_text().as_deref(), Some("Beta"));
    // Check My Review from the palette asks the agent, as the pane's button does.
    app.view.in_pane = true;
    app.run(Command::CheckReview);
    let prompt = app.take_outgoing_prompt().expect("the check's prompt");
    assert!(prompt.contains("Second"), "{prompt}");
}

/// A suggestion can be asked about without keeping it: Reply stands between Keep and
/// Dismiss, and what's asked goes to the agent, which hears it's its own suggestion. The card
/// waits on the answer, still a suggestion. It had Keep and Dismiss only.
#[test]
fn a_suggestion_can_be_asked_about_without_keeping_it() {
    let (_dir, mut app) = page("Our method is better on every benchmark.\n");
    let (made, number) = std::sync::mpsc::channel();
    app.serve(Request::Suggest {
        file: "note.md".into(),
        line: 1,
        kind: "Evidence".into(),
        quote: "every benchmark".into(),
        text: "Name the benchmarks.".into(),
        author: "Claude".into(),
        made,
    });
    let id = number.recv().unwrap();
    app.run(Command::ShowComments);
    press_beside(&mut app, "Reply", "Dismiss");
    typed(&mut app, "Which ones matter here?");
    enter(&mut app);
    let thread = app.threads.iter().find(|t| t.id == id).unwrap();
    assert_eq!(thread.suggested_by, "Claude", "still only a suggestion");
    assert_eq!(thread.replies[0].text, "Which ones matter here?");
    let text = screen(&app).text();
    assert!(text.contains("Keep") && text.contains("Goes to"), "{text}");
    let taken = take_threads(&mut app);
    assert!(taken.contains("Which ones matter here?"), "{taken}");
    let message = app.threads.iter().find(|t| t.id == id).unwrap().message();
    assert!(
        message.contains("suggested by Claude, not yet kept"),
        "{message}"
    );
}

/// A card says how long ago its comment was made, and each answer how long ago it came, in
/// its header: the comment's number was the only record of when. A comment kept from before
/// says nothing of when.
#[test]
fn a_card_says_how_long_ago_its_comment_and_answers_were_written() {
    let (_dir, mut app) = page("The cache goes first.\n\nThe tests run last.\n");
    comment(&mut app, "cache", "Why first?");
    comment(&mut app, "tests", "Which ones?");
    let now = cellix_review::threads::now();
    assert!(app.threads.iter().all(|t| now - t.at < 60), "made now");
    // Kept in the file, so it's known next time.
    let kept = cellix_review::threads::load(app.workspace.root()).unwrap();
    assert!(kept.iter().all(|t| t.at > 0), "{kept:?}");
    app.threads[0].at = now - 300;
    app.threads[1].at = 0;
    let id = app.threads[0].id;
    let (found, _) = std::sync::mpsc::channel();
    app.serve(Request::Reply {
        id,
        author: "Claude".into(),
        text: "It saves a read.".into(),
        found,
    });
    app.threads[0].replies[0].at = now - 7200;
    let text = screen(&app).text();
    assert!(text.contains("You · 5 min"), "{text}");
    assert!(text.contains("Claude · 2 h"), "{text}");
    assert_eq!(
        text.matches(" min").count(),
        1,
        "the other says nothing of when: {text}"
    );
}

/// A press on a kind's pill lists only that kind's comments, its pill lit; another press
/// lists them all. The strip counts the reviewer's own: a suggestion not yet kept was counted
/// as covering its kind. With no file's words selected the pane says how a comment is made,
/// naming the Comment button a selection shows: it named only Alt+C.
#[test]
fn a_kinds_pill_lists_that_kind_and_counts_only_your_own() {
    let (_dir, mut app) = page("The cache goes first.\n\nThe tests run last.\n");
    app.run(Command::ShowComments);
    let text = screen(&app).text();
    assert!(text.contains("then press Comment."), "{text}");
    comment(&mut app, "cache", "Why first?");
    comment(&mut app, "tests", "Which ones?");
    app.threads[0].kind = "Clarity".into();
    app.threads[1].kind = "Evidence".into();
    let (made, number) = std::sync::mpsc::channel();
    app.serve(Request::Suggest {
        file: "note.md".into(),
        line: 1,
        kind: "Evidence".into(),
        quote: "goes first".into(),
        text: "Cite the timing.".into(),
        author: "Claude".into(),
        made,
    });
    number.recv().unwrap();
    let text = screen(&app).text();
    assert!(
        text.contains("Evidence 1"),
        "the suggestion isn't counted: {text}"
    );
    press(&mut app, "Clarity 1");
    let text = screen(&app).text();
    assert!(text.contains("Why first?"), "{text}");
    assert!(
        !text.contains("Which ones?") && !text.contains("Cite the timing."),
        "{text}"
    );
    // A kind with no comments has no pill to list it by.
    assert!(!text.contains("Correctness"), "{text}");
    press(&mut app, "Clarity 1");
    let text = screen(&app).text();
    assert!(
        text.contains("Why first?") && text.contains("Which ones?"),
        "{text}"
    );
}

/// An agent that did what a comment asks says so, and its card says "Addressed by" it, with
/// Resolve and Not Done: the reviewer settles it, never the agent. Not Done begins a reply
/// saying so, which goes back to the agent; Resolve 1 addressed settles what's left.
#[test]
fn an_agent_says_it_addressed_a_comment_and_the_reviewer_settles_it() {
    let (_dir, mut app) = page("The cache goes first.\n\nThe tests run last.\n");
    comment(&mut app, "cache", "Move it later.");
    comment(&mut app, "tests", "Name them.");
    let ids: Vec<u32> = app.threads.iter().map(|t| t.id).collect();
    // As `cellix reply <id> --done "…"` sends it.
    for (id, what) in ids
        .iter()
        .zip(["moved it after the tests", "named the three"])
    {
        let (found, _) = std::sync::mpsc::channel();
        app.serve(Request::Reply {
            id: *id,
            author: "Claude".into(),
            text: cellix_review::threads::addressed(what),
            found,
        });
    }
    assert!(
        app.threads.iter().all(|t| !t.resolved),
        "the agent resolves nothing"
    );
    app.dock.open = true;
    app.dock.show_comments();
    let text = screen(&app).text();
    assert_eq!(text.matches("Addressed by Claude").count(), 2, "{text}");
    assert!(text.contains("Resolve 2 addressed"), "{text}");
    assert!(text.contains("Not Done"), "{text}");
    // Not Done, on the first: a reply saying so, which the agent hears.
    press_beside(&mut app, "Not Done", "Resolve");
    typed(&mut app, "it still runs first");
    enter(&mut app);
    let first = &app.threads[0];
    assert_eq!(
        first.replies.last().unwrap().text,
        "Not done: it still runs first"
    );
    assert!(first.addressed_by().is_none() && first.waiting());
    assert!(take_threads(&mut app).contains("Not done: it still runs first"));
    let text = screen(&app).text();
    assert!(text.contains("Resolve 1 addressed"), "{text}");
    press(&mut app, "Resolve 1 addressed");
    assert!(app.threads[1].resolved, "the addressed one settled");
    assert!(!app.threads[0].resolved, "the one not done stays");
}

/// A press on "Changed since your comment" shows on the card what changed, a word at a
/// time: what went struck through in the removed colour, what came in green. Another press
/// hides it.
#[test]
fn a_cards_pill_shows_what_changed_since_the_comment() {
    let (dir, mut app) = page("The cache goes first.\n\nThe tests stay fast on every run.\n");
    drag_over(&mut app, "tests", "every");
    app.run(Command::AddComment);
    typed(&mut app, "Even on CI?");
    enter(&mut app);
    agent_writes(
        &mut app,
        &dir,
        "The cache goes first.\n\nThe tests stay quick on every run.\n",
    );
    let (x, y) = on_page(&app, &screen(&app), "cache");
    click(&mut app, x + 1, y);
    // A row with what went and what came is the change, which the page never has.
    let in_pane = |app: &App, grid: &Grid, y: u16| -> String {
        let pane = app.dock_area().map_or(0, |pane| usize::from(pane.x));
        grid.row_text(y).chars().skip(pane).collect()
    };
    let changes_shown = |app: &App| {
        let grid = screen(app);
        (0..grid.height()).any(|y| {
            let row = in_pane(app, &grid, y);
            row.contains("fast") && row.contains("quick")
        })
    };
    assert!(!changes_shown(&app), "no change shown yet");
    press(&mut app, crate::threads::CHANGED_SINCE);
    let grid = screen(&app);
    // The row under the quote: the words as they were, and what came.
    let row = (0..grid.height())
        .find(|y| {
            let row = in_pane(&app, &grid, *y);
            row.contains("fast") && row.contains("quick")
        })
        .unwrap_or_else(|| panic!("no change row:\n{}", grid.text()));
    let pane = app.dock_area().map_or(0, |pane| pane.x);
    let text = in_pane(&app, &grid, row);
    let at = |word: &str| pane + text[..text.find(word).unwrap()].chars().count() as u16;
    assert_eq!(
        grid.cell(at("fast"), row).style.fg,
        app.view.theme.error,
        "went"
    );
    assert_eq!(
        grid.cell(at("quick"), row).style.fg,
        app.view.theme.git_added,
        "came"
    );
    press(&mut app, crate::threads::CHANGED_SINCE);
    assert!(
        !changes_shown(&app),
        "hidden again:\n{}",
        screen(&app).text()
    );
}

/// In a window as narrow as Claude Code docks Cellix in, a card is short until it's lit: two
/// rows of its words ending "…", how many answers in place of them, and its buttons only while
/// the pointer is on it. Lit, by a click on it, it's whole.
#[test]
fn a_narrow_panes_cards_are_short_until_one_is_lit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "The cache goes first.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (64, 40));
    app.open(&path).unwrap();
    app.run(Command::AddComment);
    let long = "Why first? Every read before it pays for the cold start, and the tests that \
                time the warm path would be measuring the wrong thing entirely here.";
    typed(&mut app, long);
    enter(&mut app);
    let id = app.threads[0].id;
    for answer in ["It saves a read.", "And the tests warm it first."] {
        let (found, _) = std::sync::mpsc::channel();
        app.serve(Request::Reply {
            id,
            author: "Claude".into(),
            text: answer.into(),
            found,
        });
    }
    app.lit_thread = None;
    app.dock.open = true;
    app.dock.show_comments();
    app.handle(mouse(MouseKind::Move, 0, 0));
    let text = screen(&app).text();
    assert!(text.contains("2 replies"), "{text}");
    assert!(!text.contains("entirely here"), "cut short: {text}");
    assert!(!text.contains("It saves a read"), "{text}");
    // (The pane's head has Validate All and Polish All: the card's row is what's looked at.)
    let (x, y) = find(&screen(&app), "2 replies");
    let row = screen(&app).row_text(y);
    assert!(
        !row.contains("Send to"),
        "no buttons till pointed at: {text}"
    );
    // Pointed at, its buttons stand in the row that said so: one row, what doesn't fit it
    // behind its "⋯".
    app.handle(mouse(MouseKind::Move, x, y));
    let text = screen(&app).text();
    let row = screen(&app).row_text(y);
    assert!(
        row.contains("Send to") && !text.contains("2 replies"),
        "{text}"
    );
    let row = screen(&app).row_text(y);
    let more = row[..row.find('\u{22ef}').expect("a ⋯")].chars().count() as u16;
    click(&mut app, more, y);
    let text = screen(&app).text();
    assert!(
        text.contains("Delete") && (text.contains("Resolve") || row.contains("Resolve")),
        "what has no room on its row is behind it: {text}"
    );
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
    // Lit, by a click on its words, it's whole.
    let (x, y) = find(&screen(&app), "Why first?");
    click(&mut app, x + 1, y);
    assert_eq!(app.lit_thread, Some(id));
    let text = screen(&app).text();
    assert!(text.contains("It saves a read"), "{text}");
    assert!(!text.contains("2 replies"), "{text}");
}

/// Under Check My Review, "Send 2 to Claude Code" sends what waits, every comment no agent
/// has had, in one message, as GitHub's Finish review does, and goes once it's sent. With no
/// agent here to send to, it isn't offered.
#[test]
fn the_pane_sends_whats_waiting_in_one_message() {
    let (dir, mut app) = page("The cache goes first.\n\nThe tests run last.\n");
    comment(&mut app, "cache", "Why first?");
    comment(&mut app, "tests", "Which ones?");
    let text = screen(&app).text();
    assert!(
        text.contains("Check My Review") && !text.contains("Send 2"),
        "nobody to send to: {text}"
    );
    stand_in(&mut app, "Claude Code", "heard.txt");
    app.dock.show_comments();
    press(&mut app, "Send 2 to Claude Code");
    let said = heard(&mut app, &dir.path().join("heard.txt"), "Which ones?");
    assert!(said.contains("Why first?"), "{said}");
    assert_eq!(said.lines().count(), 1, "one message: {said}");
    assert!(app.threads.iter().all(|t| !t.waiting()));
    let text = screen(&app).text();
    assert!(!text.contains("Send 2"), "{text}");
    assert!(text.contains("Waiting for Claude Code"), "{text}");
}

/// Presses `kind`'s chip under the comment being written: on a row of chips, which, unlike the
/// coverage strip's pills, has no counts.
fn press_chip(app: &mut App, kind: &str) {
    let grid = screen(app);
    let y = (0..grid.height())
        .find(|y| {
            let row = grid.row_text(*y);
            row.contains(kind) && !row.chars().any(|c| c.is_ascii_digit())
        })
        .unwrap_or_else(|| panic!("no chip {kind:?}:\n{}", grid.text()));
    let row = grid.row_text(y);
    let x = row[..row.find(kind).unwrap()].chars().count() as u16;
    click(app, x + 1, y);
}

/// A comment's kind is picked from a row of chips while it's written, the coverage strip's
/// kinds, rather than typed or left for an agent's verdict to say; the one picked is lit,
/// and another press takes it back. Changing the comment starts from its kind. A reply has
/// no chips.
#[test]
fn a_comments_kind_is_picked_from_chips_as_it_is_written() {
    let (_dir, mut app) = page("Our method is better on every benchmark.\n");
    select_word(&mut app, "better");
    app.run(Command::AddComment);
    press_chip(&mut app, "Correctness");
    press_chip(&mut app, "Correctness");
    assert_eq!(app.dock.draft.as_ref().unwrap().kind, "", "taken back");
    press_chip(&mut app, "Evidence");
    assert_eq!(app.dock.draft.as_ref().unwrap().kind, "Evidence");
    typed(&mut app, "By how much?");
    enter(&mut app);
    assert_eq!(app.threads[0].kind, "Evidence");
    let text = screen(&app).text();
    assert!(
        text.contains("Evidence 1") && text.contains("You · Evidence"),
        "{text}"
    );
    // Changed, it starts from its kind, and takes another.
    press_button(&mut app, "Edit");
    assert_eq!(app.dock.draft.as_ref().unwrap().kind, "Evidence");
    press_chip(&mut app, "Clarity");
    enter(&mut app);
    assert_eq!(app.threads[0].kind, "Clarity");
    // A reply is about the comment, whose kind it has.
    press_button(&mut app, "Reply");
    let grid = screen(&app);
    let chips = (0..grid.height()).any(|y| {
        let row = grid.row_text(y);
        row.contains("Structure") && !row.chars().any(|c| c.is_ascii_digit())
    });
    assert!(!chips, "no chips on a reply:\n{}", grid.text());
}

/// What waits for an agent, as `cellix comments --waiting` gives it: everything the prompt
/// hook would hand over.
fn waiting(app: &mut App) -> String {
    let (sender, answer) = std::sync::mpsc::channel();
    app.serve(Request::Waiting(sender));
    answer.recv().unwrap()
}

/// What waits for an agent, which the Claude Code mod counts and sends a turn for: the
/// review's comments on code, a page's comment and a suggestion kept on a page, each once,
/// and none already told. Reading it takes nothing, so the prompt hook still hands each over
/// once. The mod read `cellix comments`, the review's alone, so a page's comments weren't
/// counted and sending them inside Claude Code started no turn.
#[test]
fn what_waits_lists_a_pages_comments_and_kept_suggestions_without_taking_them() {
    let (dir, mut app) = page("The cache goes first.\n\nThe tests run last.\n");
    comment(&mut app, "cache", "Told already.");
    assert!(take_threads(&mut app).contains("Told already."));
    comment(&mut app, "tests", "Which ones?");
    let (made, number) = std::sync::mpsc::channel();
    app.serve(Request::Suggest {
        file: "note.md".into(),
        line: 1,
        kind: "Evidence".into(),
        quote: "goes first".into(),
        text: "Cite the timing.".into(),
        author: "Claude".into(),
        made,
    });
    let suggested = number.recv().unwrap();
    assert!(
        !waiting(&mut app).contains("Cite the timing."),
        "not the agent's own"
    );
    app.keep_suggestion(suggested);
    let code = dir.path().join("lib.rs");
    fs::write(&code, "fn main() {}\n").unwrap();
    app.open(&code).unwrap();
    app.run(Command::AddComment);
    typed(&mut app, "Return early here.");
    enter(&mut app);
    let listed = waiting(&mut app);
    let comments: Vec<serde_json::Value> = serde_json::from_str(&listed).unwrap();
    let texts: Vec<&str> = comments.iter().filter_map(|c| c["text"].as_str()).collect();
    assert_eq!(
        texts,
        ["Return early here.", "Which ones?", "Cite the timing."],
        "{listed}"
    );
    assert_eq!(waiting(&mut app), listed, "read, not taken");
    let taken = take_threads(&mut app);
    assert!(
        taken.contains("Which ones?") && taken.contains("Cite the timing."),
        "{taken}"
    );
    assert!(
        !taken.contains("Return early"),
        "the review's go by `take`: {taken}"
    );
    let after: Vec<serde_json::Value> = serde_json::from_str(&waiting(&mut app)).unwrap();
    assert_eq!(after.len(), 1, "only the review's comment waits now");
}

/// A comment becomes a to-do the author keeps in the shared list: Make a To-do on the card
/// opens the dialog with the fix named and the words it's about quoted, the save writes the
/// link with the to-do in one line of the log, and the row's Open Discussion comes back to
/// the comment.
#[test]
fn a_comment_becomes_a_to_do_that_opens_it() {
    let (dir, mut app) = page("The sample held 24 plots.\n");
    comment(&mut app, "24", "This should be 36 after the recount.");
    let id = app
        .threads
        .iter()
        .find(|thread| thread.text.contains("36"))
        .map(|thread| thread.id)
        .expect("the comment");

    // A right click on the card has Make a To-do.
    let (x, y) = find(&screen(&app), "This should be 36");
    app.handle(mouse(MouseKind::Right, x + 1, y));
    app.handle(mouse(MouseKind::Up, x + 1, y));
    let (x, y) = find(&screen(&app), "Make a To-do");
    click(&mut app, x + 1, y);

    // The dialog holds the fix and the words the comment was made on.
    let text = screen(&app).text();
    assert!(
        text.contains("This should be 36 after the recount."),
        "the comment's words name it:\n{text}"
    );
    assert!(text.contains("> 24"), "the words quoted:\n{text}");

    // Ctrl+Enter saves it, with the link, in one line of the log.
    app.handle(Event::Key(KeyEvent {
        key: Key::Enter,
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
    let items = cellix_review::todos::list(dir.path());
    let item = items
        .iter()
        .find(|item| item.text == "This should be 36 after the recount.")
        .unwrap_or_else(|| panic!("the to-do isn't in the log: {items:?}"));
    assert_eq!(
        item.comment,
        Some(cellix_review::todos::CommentLink {
            file: "note.md".to_string(),
            comment: id
        })
    );

    // Its row's menu opens the discussion it came out of. The row is found by its number,
    // which its title follows: cut short by the sidebar, the title alone is the card's too.
    app.run(Command::ShowTodos);
    let (x, y) = find(&screen(&app), "#1 This should");
    app.handle(mouse(MouseKind::Right, x + 1, y));
    app.handle(mouse(MouseKind::Up, x + 1, y));
    let labels = match &app.view.overlay {
        super::Overlay::Menu(menu) => menu.labels(),
        _ => panic!("no menu:\n{}", screen(&app).text()),
    };
    assert!(
        labels.iter().any(|label| label == "Open Discussion"),
        "{labels:?}"
    );
    let (x, y) = find(&screen(&app), "Open Discussion");
    click(&mut app, x + 1, y);
    assert_eq!(app.dock.front, crate::dock::Front::Comments);
    let text = screen(&app).text();
    assert!(
        text.contains("This should be 36 after the recount."),
        "the comment shows again:\n{text}"
    );
}

/// The document-review exercise opens at its comment, with the prepared reply waiting in the
/// Inbox, and comes back there when the workspace is opened again: a reviewer can quit and
/// pick it up.
#[test]
fn the_document_review_exercise_opens_at_its_comment() {
    let dir = tempfile::tempdir().unwrap();
    crate::exercise::create(dir.path()).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let text = screen(&app).text();
    assert!(
        text.contains("The study sampled 24 plots"),
        "the changed sentence is open:\n{text}"
    );
    assert!(
        text.contains("The table counts 36 plots"),
        "its comment is in view:\n{text}"
    );
    assert!(
        text.contains("suggests a rewrite"),
        "the correction stands beside the passage:\n{text}"
    );
    assert!(
        app.inbox.has("reply:1"),
        "the reply waits in the Inbox: {:?}",
        app.inbox.items
    );

    // Its cited table can be followed, and the sentence come back to.
    let grid = screen(&app);
    let (x, y) = find(&grid, "Table 1");
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Left,
        x,
        y,
        fine_x: x as f32,
        fine_y: y as f32 + 0.5,
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
    app.handle(mouse(MouseKind::Up, x, y));
    assert!(
        screen(&app).text().contains("Pairs kept"),
        "the cited table opens:\n{}",
        screen(&app).text()
    );
    // Back to its sentence, from the tab the table opened in.
    let (x, y) = find(&screen(&app), "methods.md");
    click(&mut app, x + 1, y);
    assert!(
        screen(&app).text().contains("The study sampled 24 plots"),
        "and back to the sentence:\n{}",
        screen(&app).text()
    );

    // From Notifications, the reply opens the changed sentence.
    assert!(app.inbox.has("reply:1"), "the reply waits");
    app.attend("reply:1");
    assert!(
        screen(&app).text().contains("The study sampled 24 plots"),
        "Notifications go to the passage"
    );

    // Quitting and opening the workspace again comes back to the same comment.
    drop(app);
    let app = App::new(dir.path().to_path_buf(), (150, 40));
    assert!(
        screen(&app).text().contains("The table counts 36 plots"),
        "the comment is back"
    );
    assert!(app.inbox.has("reply:1"), "and the reply waits again");
}

/// The palette offers the exercise, and choosing it makes the workspace fresh and opens it.
#[test]
fn the_palette_opens_the_document_review_exercise() {
    let (_dir, mut app) = page("A page.\n");
    app.run(Command::CommandPalette);
    typed(&mut app, "Try a Document Review");
    let text = screen(&app).text();
    assert!(
        text.contains("Help: Try a Document Review"),
        "the command is listed:\n{text}"
    );
    enter(&mut app);
    let Some(super::WorkspaceRequest::Open(folder)) = app.workspace_request.clone() else {
        panic!(
            "the exercise asks for its workspace: {:?}",
            app.workspace_request
        );
    };
    assert!(folder.join("methods.md").is_file(), "{folder:?}");
    assert!(
        folder.join(".cellix").join("exercise.json").is_file(),
        "{folder:?}"
    );
}
