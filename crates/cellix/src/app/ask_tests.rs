//! Ask: a side question about a selection, answered by a stand-in for the agent's command line
//! that writes down what it was given and prints what the real one prints. Driven through the
//! App's input and the Grid it draws. No test here runs a real agent: the App finds command
//! lines only on the PATH a test names (`side_path`), and these name a folder of stand-ins.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use cellix_agent::{AgentEvent, AgentState, Request};

use super::App;
use super::side::{DISMISS, FOLLOW_UP, KEEP, MAKE_COMMENT, Phase, SET_UP, WITH_AGENT, Why};
use crate::field::TextBox;

/// How long a test waits for a stand-in, on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(120);

/// The document every test asks about: a heading, a section under it, and the words.
const NOTE: &str =
    "# Notes\n\n## Method\n\nWe rely on ICL to adapt the model.\n\nThe cache goes first.\n";

/// What Claude Code prints, recorded from a real run and cut to what matters: its session,
/// a message streamed in two pieces, and its result.
pub(crate) const CLAUDE: &[&str] = &[
    r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
    r#"{"type":"stream_event","event":{"type":"message_start"}}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"In-context"}}}"#,
    "WAIT",
    r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":" learning: the model learns from examples in its prompt."}}}"#,
    r#"{"type":"result","subtype":"success","is_error":false,"result":"In-context learning: the model learns from examples in its prompt."}"#,
];

/// A project with the note open, the App finding command lines only in its `bin` folder.
fn page() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    fs::write(&path, NOTE).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&path).unwrap();
    app.side_path = Some(dir.path().join("bin").into_os_string());
    (dir, app)
}

/// A stand-in for `program`: it writes its arguments, one a line, its input and whether it
/// was told it's a side question beside itself, then prints `lines`. At a line "WAIT" it waits
/// for a file named `go` before printing the rest, so a test can see what came before.
pub(crate) fn stand_in(dir: &Path, program: &str, lines: &[&str]) {
    let bin = dir.join("bin");
    let out = bin.join(format!("{program}.out"));
    fs::write(&out, lines.join("\n") + "\n").unwrap();
    let record = bin.join(program);
    let script = format!(
        "#!/bin/sh\n\
         n=$(/bin/cat '{rec}.runs' 2>/dev/null || echo 0); n=$((n + 1)); echo $n > '{rec}.runs'\n\
         printf '%s\\n' \"$@\" > '{rec}.args.'$n\n\
         printf '%s' \"$CELLIX_SIDE_QUESTION\" > '{rec}.side'\n\
         /bin/cat > '{rec}.prompt.'$n\n\
         while IFS= read -r line; do\n\
           if [ \"$line\" = WAIT ]; then\n\
             while [ ! -e '{go}' ]; do /bin/sleep 0.05; done\n\
           else\n\
             printf '%s\\n' \"$line\"\n\
           fi\n\
         done < '{out}'\n",
        rec = record.with_extension("").display(),
        go = dir.join("go").display(),
        out = out.display(),
    );
    let path = bin.join(program);
    crate::test_program::write_program(&path, script).unwrap();
}

/// What the stand-in for `program` was given on its `run`th run: its arguments and its input.
pub(crate) fn given(dir: &Path, program: &str, run: usize) -> (Vec<String>, String) {
    let base = dir.join("bin").join(program);
    let args = fs::read_to_string(format!("{}.args.{run}", base.display())).unwrap_or_default();
    let prompt = fs::read_to_string(format!("{}.prompt.{run}", base.display())).unwrap_or_default();
    (args.lines().map(str::to_string).collect(), prompt)
}

pub(crate) fn runs(dir: &Path, program: &str) -> usize {
    let base = dir.join("bin").join(program);
    fs::read_to_string(format!("{}.runs", base.display()))
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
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

fn key(app: &mut App, key: Key) {
    app.handle(Event::Key(KeyEvent::plain(key)));
}

fn find(grid: &Grid, text: &str) -> (u16, u16) {
    for y in 0..grid.height() {
        if let Some(i) = grid.row_text(y).find(text) {
            return (grid.row_text(y)[..i].chars().count() as u16, y);
        }
    }
    panic!("{text:?} not on screen:\n{}", grid.text());
}

/// Selects a word on the page with a double click.
fn select_word(app: &mut App, word: &str) {
    let (x, y) = find(&screen(app), word);
    click(app, x + 1, y);
    click(app, x + 1, y);
}

/// Selects `word` in the file in front, as a double click on it does, without the clicks:
/// two selections made by double clicks in a row count as a triple click.
fn select(app: &mut App, word: &str) {
    let editor = app.editor_mut().unwrap();
    let text = editor.buffer.text();
    let start = text[..text.find(word).unwrap()].chars().count();
    editor.selections.set_single(cellix_core::Selection {
        anchor: start,
        head: start + word.chars().count(),
        goal: None,
    });
}

/// Presses the button that says `words` on the card.
fn press(app: &mut App, words: &str) {
    let (x, y) = find(&screen(app), words);
    click(app, x + 1, y);
}

/// Polls until the screen shows `want`.
fn shows(app: &mut App, want: &str) -> Grid {
    let deadline = Instant::now() + PATIENCE;
    loop {
        app.poll();
        let grid = screen(app);
        if grid.text().contains(want) {
            return grid;
        }
        assert!(
            Instant::now() < deadline,
            "never showed {want:?}:\n{}",
            grid.text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Polls until the card has its answer whole.
fn answered(app: &mut App) -> Grid {
    let deadline = Instant::now() + PATIENCE;
    loop {
        app.poll();
        let whole = match app.route.window(|w| w.asked_whole()) {
            Some(whole) => whole,
            None => app.side.as_ref().is_some_and(|s| s.running.is_none()),
        };
        if whole {
            return screen(app);
        }
        assert!(
            Instant::now() < deadline,
            "never answered:\n{}",
            screen(app).text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What the prompt hook would be handed now, and what waits.
fn handed(app: &mut App) -> (String, String) {
    let (sender, answer) = std::sync::mpsc::channel();
    app.serve(Request::TakeThreads(sender));
    let taken = answer.recv().unwrap();
    let (sender, answer) = std::sync::mpsc::channel();
    app.serve(Request::Waiting(sender));
    (taken, answer.recv().unwrap())
}

/// Ask on a selection opens a field under it with the quick questions; Enter runs Claude Code
/// once, read-only, given the whole document with the selection marked and the headings it's
/// under, and its answer streams onto the card under the words. Nothing of it is a comment:
/// none is made, the comment waiting isn't handed over, and the hook would hand nothing.
#[test]
fn ask_runs_the_agent_read_only_on_the_whole_document_and_streams_the_answer() {
    let (dir, mut app) = page();
    stand_in(dir.path(), "claude", CLAUDE);
    // A comment waits for the agent, which a side question must leave alone.
    select_word(&mut app, "cache");
    app.run(Command::AddComment);
    typed(&mut app, "Why first?");
    key(&mut app, Key::Enter);
    app.dock.open = false;
    select_word(&mut app, "ICL");
    let grid = screen(&app);
    assert!(grid.text().contains("Ask (Alt"), "{}", grid.text());
    assert!(!grid.text().contains("Ask Agent"), "{}", grid.text());
    app.run(Command::AskAgent);
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        text.contains("Ask about ‘ICL’…"),
        "the field's hint: {text}"
    );
    for quick in ["Explain", "Define", "Simplify"] {
        assert!(text.contains(quick), "{quick}: {text}");
    }
    // The card stands under the words.
    let (_, words) = find(&grid, "We rely on ICL");
    let (_, field) = find(&grid, "Ask about ‘ICL’…");
    assert!(field > words, "under the words: {field} over {words}");
    typed(&mut app, "What is it?");
    key(&mut app, Key::Enter);
    // The first piece shows while the rest is still to come, with the spinner.
    let grid = shows(&mut app, "In-context");
    assert!(!grid.text().contains("learning"), "{}", grid.text());
    assert!(app.side.as_ref().unwrap().running.is_some());
    fs::write(dir.path().join("go"), "").unwrap();
    let grid = answered(&mut app);
    let text = grid.text();
    assert!(text.contains("learns from"), "{text}");
    assert!(
        text.contains("What is it?"),
        "the question heads it: {text}"
    );
    for button in ["Copy", FOLLOW_UP, MAKE_COMMENT, DISMISS] {
        assert!(text.contains(button), "{button}: {text}");
    }
    // What it was given: read-only tools, its answer streamed, the prompt on its input.
    assert_eq!(runs(dir.path(), "claude"), 1);
    let (args, prompt) = given(dir.path(), "claude", 1);
    for want in [
        "-p",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "Read,Grep,Glob",
        "Bash,Edit,Write,MultiEdit,NotebookEdit",
    ] {
        assert!(args.iter().any(|a| a == want), "{want}: {args:?}");
    }
    let allowed = args.iter().position(|a| a == "--allowedTools").unwrap();
    assert_eq!(args[allowed + 1], "Read,Grep,Glob");
    let denied = args.iter().position(|a| a == "--disallowedTools").unwrap();
    assert_eq!(args[denied + 1], "Bash,Edit,Write,MultiEdit,NotebookEdit");
    assert!(!args.iter().any(|a| a == "--resume"), "{args:?}");
    let side = fs::read_to_string(dir.path().join("bin/claude.side")).unwrap();
    assert_eq!(
        side, "1",
        "told it's a side question, which the hooks leave alone"
    );
    // The whole document, the selection marked, its headings, its path, the question.
    assert!(
        prompt.contains("We rely on ⟦ICL⟧ to adapt the model."),
        "{prompt}"
    );
    assert!(
        prompt.contains("The cache goes first."),
        "the whole of it: {prompt}"
    );
    assert!(
        prompt.contains("The selection is under: Notes › Method"),
        "{prompt}"
    );
    assert!(prompt.contains("notes.md"), "{prompt}");
    assert!(prompt.contains("What is it?"), "{prompt}");
    assert!(prompt.contains("Answer only this question"), "{prompt}");
    // No comment is handed over, made or counted.
    assert!(
        !prompt.contains("Why first?"),
        "the comment went with it: {prompt}"
    );
    assert_eq!(app.threads.len(), 1, "no comment made of the question");
    let (taken, waiting) = handed(&mut app);
    assert!(
        taken.contains("Why first?"),
        "the comment still waits: {taken}"
    );
    assert!(!taken.contains("What is it?") && !waiting.contains("What is it?"));
    // Dismissed, it's gone.
    key(&mut app, Key::Esc);
    assert!(app.side.is_none());
    assert!(!screen(&app).text().contains("learns from"));
}

/// The next question about the same document goes on in its side conversation, by the session
/// id the first run gave, and doesn't send the document again; Follow Up on the card goes on
/// in it too. The ids are kept with Cellix's own state, not in the project.
#[test]
fn later_questions_and_follow_ups_resume_the_documents_side_conversation() {
    let (dir, mut app) = page();
    let quick: Vec<&str> = CLAUDE.iter().copied().filter(|l| *l != "WAIT").collect();
    stand_in(dir.path(), "claude", &quick);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    press(&mut app, "Define");
    answered(&mut app);
    let (args, prompt) = given(dir.path(), "claude", 1);
    assert!(!args.iter().any(|a| a == "--resume"), "{args:?}");
    assert!(prompt.contains("Define this term"), "{prompt}");
    // Follow Up: a field in the card, which goes on in the same conversation.
    press(&mut app, FOLLOW_UP);
    typed(&mut app, "And in one word?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (args, prompt) = given(dir.path(), "claude", 2);
    let resume = args.iter().position(|a| a == "--resume").expect("resumed");
    assert_eq!(args[resume + 1], "side-1");
    assert!(!args.iter().any(|a| a == "--fork-session"), "{args:?}");
    assert!(prompt.contains("And in one word?"), "{prompt}");
    assert!(
        !prompt.contains("The cache goes first."),
        "not the document again: {prompt}"
    );
    key(&mut app, Key::Esc);
    // Another question on other words of the same document: the same conversation.
    select(&mut app, "cache");
    app.run(Command::AskAgent);
    typed(&mut app, "Why?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (args, prompt) = given(dir.path(), "claude", 3);
    let resume = args.iter().position(|a| a == "--resume").expect("resumed");
    assert_eq!(args[resume + 1], "side-1");
    assert!(prompt.contains("⟦cache⟧"), "{prompt}");
    assert!(
        !prompt.contains("We rely on ICL"),
        "the document unchanged isn't sent: {prompt}"
    );
    // Kept outside the project.
    let kept = crate::ask::load(app.workspace.root());
    assert_eq!(
        kept.get("notes.md").map(|k| k.session.as_str()),
        Some("side-1")
    );
    // Nothing in the project says it, but the stand-in's own lines.
    let stand_ins = dir.path().join("bin");
    let told: Vec<PathBuf> = walk(dir.path())
        .into_iter()
        .filter(|p| !p.starts_with(&stand_ins))
        .filter(|p| fs::read_to_string(p).is_ok_and(|t| t.contains("side-1")))
        .collect();
    assert!(told.is_empty(), "the id is in the project: {told:?}");
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// Make a Comment turns the question and its answer into a review comment on the same words:
/// the question is the comment, Clarity its kind, the answer its first reply, by the agent.
#[test]
fn make_a_comment_turns_the_question_and_answer_into_a_comment() {
    let (dir, mut app) = page();
    let quick: Vec<&str> = CLAUDE.iter().copied().filter(|l| *l != "WAIT").collect();
    stand_in(dir.path(), "claude", &quick);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    typed(&mut app, "What is it?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    assert!(app.threads.is_empty());
    press(&mut app, MAKE_COMMENT);
    assert!(app.side.is_none(), "the card goes");
    assert_eq!(app.threads.len(), 1);
    let thread = &app.threads[0];
    assert_eq!(thread.quote, "ICL");
    assert_eq!(thread.text, "What is it?");
    assert_eq!(thread.kind, "Clarity");
    assert_eq!(thread.line, 5);
    assert_eq!(thread.replies.len(), 1);
    assert_eq!(thread.replies[0].author, "Claude Code");
    assert!(
        thread.replies[0].text.contains("learns from examples"),
        "{:?}",
        thread.replies
    );
    assert!(!thread.waiting(), "the reviewer sends it on with a reply");
    let text = screen(&app).text();
    assert!(text.contains("What is it?"), "in the Comments pane: {text}");
}

/// Codex and Gemini CLI are each given their own read-only, non-interactive arguments, and
/// their answers fill the card the same way; a second question resumes their conversation.
#[test]
fn codex_and_gemini_answer_read_only_and_resume_their_own_conversations() {
    let (dir, mut app) = page();
    stand_in(
        dir.path(),
        "codex",
        &[
            r#"{"type":"thread.started","thread_id":"t-9"}"#,
            r#"{"type":"item.started","item":{"type":"command_execution","command":"rg ICL"}}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"Codex says: in-context learning."}}"#,
            r#"{"type":"turn.completed","usage":{}}"#,
        ],
    );
    stand_in(
        dir.path(),
        "gemini",
        &[
            r#"{"type":"init","session_id":"g-2","model":"m"}"#,
            r#"{"type":"message","role":"assistant","content":"Gemini says: ","delta":true}"#,
            r#"{"type":"message","role":"assistant","content":"in-context learning.","delta":true}"#,
            r#"{"type":"result","status":"success","stats":{}}"#,
        ],
    );
    let root = app.workspace.root().display().to_string();
    for (setting, program, says) in [
        ("codex", "codex", "Codex says"),
        ("gemini", "gemini", "Gemini says"),
    ] {
        app.settings.ask_agent = Some(setting.to_string());
        for run in 1..=2 {
            select(&mut app, "ICL");
            app.run(Command::AskAgent);
            key(&mut app, Key::Enter);
            let text = answered(&mut app).text();
            assert!(text.contains(says), "{text}");
            assert!(text.contains("in-context learning."), "{text}");
            key(&mut app, Key::Esc);
            let (args, prompt) = given(dir.path(), program, run);
            assert!(prompt.contains("⟦ICL⟧"), "{prompt}");
            assert!(
                prompt.contains("Explain this"),
                "Enter with nothing typed explains: {prompt}"
            );
            match (program, run) {
                ("codex", 1) => assert_eq!(
                    args,
                    [
                        "exec",
                        "--sandbox",
                        "read-only",
                        "--json",
                        "--skip-git-repo-check",
                        "-C",
                        &root,
                        "-"
                    ]
                ),
                ("codex", _) => assert_eq!(
                    args,
                    [
                        "exec",
                        "resume",
                        "--json",
                        "--skip-git-repo-check",
                        "-c",
                        "sandbox_mode=\"read-only\"",
                        "t-9",
                        "-"
                    ]
                ),
                (_, 1) => assert_eq!(
                    args,
                    [
                        "--output-format",
                        "stream-json",
                        "--approval-mode",
                        "default",
                        "-p",
                        "Answer the question above."
                    ]
                ),
                _ => assert_eq!(
                    args,
                    [
                        "--output-format",
                        "stream-json",
                        "--approval-mode",
                        "default",
                        "--resume",
                        "g-2",
                        "-p",
                        "Answer the question above."
                    ]
                ),
            }
        }
    }
}

/// With no agent's command line installed, the card says what Ask needs and has a button to
/// Settings › Integrations; with the setting naming one not installed, it says so.
#[test]
fn ask_with_no_agent_installed_says_what_it_needs() {
    let (_dir, mut app) = page();
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    let text = screen(&app).text();
    assert!(text.contains("Ask needs an agent"), "{text}");
    assert!(text.contains("none of them"), "{text}");
    app.settings.ask_agent = Some("codex".to_string());
    key(&mut app, Key::Esc);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    let text = screen(&app).text();
    assert!(text.contains("agent is Codex"), "{text}");
    press(&mut app, SET_UP);
    assert!(app.side.is_none());
    let page = app.settings_page.as_ref().expect("Settings opened");
    assert_eq!(page.section, crate::settings_page::Section::Integrations);
}

/// What goes wrong says so on the card in words: not signed in, a failure the command line
/// gave, and an answer that took too long, which is stopped.
#[test]
fn a_failed_answer_says_why_on_the_card() {
    let (dir, mut app) = page();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"s"}"#,
            r#"{"type":"assistant","error":"authentication_failed","message":{"content":[{"type":"text","text":"Not logged in · Please run /login"}]}}"#,
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#,
        ],
    );
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    key(&mut app, Key::Enter);
    let text = answered(&mut app).text();
    assert!(text.contains("isn't signed in"), "{text}");
    assert!(text.contains("Try Again"), "{text}");
    key(&mut app, Key::Esc);
    // One that never answers is stopped at the limit.
    stand_in(dir.path(), "claude", &["WAIT"]);
    app.side_limit = Duration::from_millis(400);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    key(&mut app, Key::Enter);
    let text = answered(&mut app).text();
    assert!(text.contains("took too long"), "{text}");
}

/// The agent's name on an answered card ends where its buttons do, 24 px inside the card's
/// line, as every card's content keeps: two columns in, it ended 37 px inside it where the
/// buttons and the follow-up's field end 25 in (the release review of 0.12.0,
/// q4-ask-follow-up). Measured in what's painted.
#[test]
fn the_answers_agent_ends_where_the_buttons_do() {
    use cellix_render::{FontMeasure, Paint, UNIT};
    let (dir, mut app) = page();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"s"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"It learns from examples."}"#,
        ],
    );
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    key(&mut app, Key::Enter);
    let grid = answered(&mut app);
    assert!(grid.text().contains("It learns"), "{}", grid.text());
    let px = |units: i32| units as f32 * 17.0 / UNIT as f32;
    let name = (grid.paint.iter()).find_map(|p| match p {
        Paint::Text {
            x,
            text,
            align_right: true,
            ..
        } if text == "Claude Code" => Some(px(*x)),
        _ => None,
    });
    let name = name.unwrap_or_else(|| panic!("the agent's name: {}", grid.text()));
    let card = (grid.paint.iter()).find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } if px(bounds.x) < name && name <= px(bounds.x + bounds.w) => Some(bounds),
        _ => None,
    });
    let card = card.expect("the card");
    let room = px(card.x + card.w) - name;
    // Its line and the blended pixel inside it, and 24 px of ground (`App::card_room`).
    assert!((room - 26.0).abs() <= 1.0, "{room} px from the card's edge");
}

/// Where a Claude Code agent works here with a session its hooks have named, Ask offers to ask
/// in a copy of that agent's conversation (layer 4): the run resumes the agent's session with
/// `--fork-session`, so the agent never sees the question, and a follow-up goes on in the copy,
/// not in the agent's. With no such agent it isn't offered.
#[test]
fn with_the_agents_conversation_asks_in_a_copy_of_it() {
    let (dir, mut app) = page();
    let quick: Vec<&str> = CLAUDE.iter().copied().filter(|l| *l != "WAIT").collect();
    stand_in(dir.path(), "claude", &quick);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    let text = screen(&app).text();
    assert!(text.contains("Simplify"), "{text}");
    assert!(!text.contains(WITH_AGENT), "no agent to copy: {text}");
    key(&mut app, Key::Esc);
    // A Claude Code agent in the side pane, its session said by its hooks.
    let script = "printf ready; exec /bin/cat > /dev/null".to_string();
    let argv = ["sh".to_string(), "-c".to_string(), script];
    let root = app.workspace.root().to_path_buf();
    app.start_session("Claude Code", &argv, &[], &root);
    app.serve(Request::Agent(AgentEvent {
        session: "main-7".into(),
        agent: "Claude Code".into(),
        state: AgentState::Working,
        detail: "Working".into(),
        folder: root.display().to_string(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    press(&mut app, WITH_AGENT);
    assert!(app.side.as_ref().unwrap().copy, "chosen");
    typed(&mut app, "How does the work use it?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (args, prompt) = given(dir.path(), "claude", 1);
    let resume = args.iter().position(|a| a == "--resume").expect("resumed");
    assert_eq!(args[resume + 1], "main-7");
    assert!(args.iter().any(|a| a == "--fork-session"), "{args:?}");
    assert!(
        args.iter().any(|a| a == "Read,Grep,Glob"),
        "read-only: {args:?}"
    );
    assert!(prompt.contains("copy of the conversation"), "{prompt}");
    assert!(prompt.contains("⟦ICL⟧"), "{prompt}");
    // Its follow-up goes on in the copy, which the stand-in named side-1.
    press(&mut app, FOLLOW_UP);
    typed(&mut app, "And briefly?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (args, _) = given(dir.path(), "claude", 2);
    let resume = args.iter().position(|a| a == "--resume").expect("resumed");
    assert_eq!(args[resume + 1], "side-1");
    assert!(!args.iter().any(|a| a == "--fork-session"), "{args:?}");
    // The copy isn't kept as the document's own side conversation.
    let kept = crate::ask::load(app.workspace.root());
    assert!(!kept.contains_key("notes.md"), "{kept:?}");
}

/// A card over a picture hides only what it covers: in the card's last row the picture shows
/// whole from just under the panel's foot, and on every row past it, and the panel itself still
/// covers it. The card's last row was cleared whole, so no words show half covered, and with
/// them the picture: an equation under the Ask card lost 29 px of its first line under the
/// card's foot (the release review of 0.12.0, q4-ask-follow-up). Every card in a corner or
/// over a page is drawn the same way (`App::draw_card_led`). Measured in the rendered pixels.
#[test]
fn a_card_over_a_picture_hides_only_what_it_covers() {
    use cellix_render::{FontMeasure, Paint, Pixels, UNIT};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    let text = "# Notes\n\nWe rely on ICL to adapt the model.\n\n![Plot](plot.png)\n\nThe end.\n";
    fs::write(&path, text).unwrap();
    let red = image::Rgba([200, 30, 30, 255]);
    let plot = image::RgbaImage::from_pixel(1200, 900, red);
    plot.save(dir.path().join("plot.png")).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    app.open(&path).unwrap();
    app.side_path = Some(dir.path().join("bin").into_os_string());
    stand_in(dir.path(), "claude", CLAUDE);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    let grid = screen(&app);
    assert!(grid.text().contains("Ask a"), "the field: {}", grid.text());
    let (wide, tall) = (17.0, 50.0);
    let px = |units: i32, size: f32| units as f32 * size / UNIT as f32;
    let card = (grid.paint.iter()).find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } => Some(*bounds),
        _ => None,
    });
    let card = card.expect("the card's panel");
    let plot = (grid.paint.iter()).find_map(|p| match p {
        Paint::Image { bounds, bitmap, .. } if bitmap.kind == Pixels::Rgba => Some(*bounds),
        _ => None,
    });
    let plot = plot.unwrap_or_else(|| panic!("the picture: {}", grid.text()));
    let foot = px(card.y + card.h, tall);
    let (top, bottom) = (px(plot.y, tall), px(plot.y + plot.h, tall));
    assert!(
        top < foot - tall && bottom > foot + tall,
        "the card ({:.0}..{foot:.0} px) stands over the picture's top ({top:.0}..{bottom:.0} px)",
        px(card.y, tall)
    );
    // Columns the card and the picture share.
    let left = px(card.x.max(plot.x), wide).ceil() as usize + 2;
    let right = px((card.x + card.w).min(plot.x + plot.w), wide).floor() as usize - 2;
    assert!(right > left + 100, "they share {left}..{right} px");
    let last = (foot / tall).floor() as u16;
    let end = ((bottom / tall).ceil() as u16).min(grid.height() - 1);
    let rows = super::strip_tests::picture;
    let lit = |pixel: cellix_render::Rgb| i32::from(pixel.0) - i32::from(pixel.1) > 60;
    // Under the panel's foot, a few pixels for its shadow, to the picture's foot or the screen's.
    let first = foot.ceil() as usize + 4;
    for y in last..end {
        let image = rows(&grid, y);
        for (line, pixels) in image.iter().enumerate() {
            let at = f32::from(y) * tall + line as f32;
            if (at as usize) < first || at >= bottom - 1.0 {
                continue;
            }
            for x in [left, (left + right) / 2, right] {
                assert!(
                    lit(pixels[x]),
                    "the picture under the card's foot ({foot:.0} px) at x{x} y{at:.0}: {:?}",
                    pixels[x]
                );
            }
        }
    }
    // And the panel still hides it, in its middle and on its last row.
    let inside = foot - 8.0;
    let image = rows(&grid, (inside / tall) as u16);
    let pixel = image[(inside % tall) as usize][(left + right) / 2];
    assert!(!lit(pixel), "the card covers the picture: {pixel:?}");
}

/// A long question wraps in Ask's field as a comment does in its box: every word stays inside
/// the box and in view, the box grows a line at a time up to five and then keeps the caret's
/// in view, and a press on a wrapped line puts the caret there. Its words went on one row, past
/// the box's right edge, where they couldn't be seen (the user's feedback of 24 Nov).
#[test]
fn a_long_question_wraps_in_asks_field_and_stays_in_view() {
    // Narrow, so the question wraps well before it's long.
    let (dir, mut app) = page();
    stand_in(dir.path(), "claude", CLAUDE);
    app.handle(Event::Resize(70, 40));
    select_word(&mut app, "ICL");
    app.run(Command::AskAgent);
    let words: Vec<String> = (1..=24).map(|n| format!("word{n:02}")).collect();
    typed(&mut app, &words.join(" "));
    let card = app.side_card().unwrap().area;
    let grid = screen(&app);
    // The box's rows: those the words are on, all inside the card and its box.
    let rows: Vec<u16> = (card.y..card.bottom())
        .filter(|y| grid.row_text(*y).contains("word"))
        .collect();
    assert!(
        (2..=5).contains(&rows.len()),
        "{} rows in {card:?}: {}",
        rows.len(),
        grid.text()
    );
    let shown: String = rows.iter().map(|y| grid.row_text(*y) + " ").collect();
    // The last words, where the caret is, show in full; the rest scrolled above it.
    for word in &words[words.len() - 4..] {
        assert!(shown.contains(word.as_str()), "{word}: {shown}");
    }
    for y in &rows {
        let row = grid.row_text(*y);
        let end = row.trim_end().chars().count() as u16;
        assert!(end < card.right(), "a word past the card's edge: {row}");
    }
    // Short enough, every word shows.
    let field = app.side.as_mut().unwrap().field.as_mut().unwrap();
    *field = TextBox::from(words[..12].join(" "));
    let grid = screen(&app);
    let all: String = (card.y..app.side_card().unwrap().area.bottom())
        .map(|y| grid.row_text(y) + " ")
        .collect();
    for word in &words[..12] {
        assert!(all.contains(word.as_str()), "{word}: {all}");
    }
    // A press on the second line's first word puts the caret before it.
    let card = app.side_card().unwrap().area;
    let lines: Vec<u16> = (card.y..card.bottom())
        .filter(|y| grid.row_text(*y).contains("word"))
        .collect();
    assert!(lines.len() >= 2, "{all}");
    // The row runs across the whole window, editor and sidebar included: the word pressed
    // is the field's first, inside the card, not the first word anywhere on that row.
    let row: Vec<char> = grid.row_text(lines[1]).chars().collect();
    let to = (card.right() as usize).min(row.len());
    let from = (card.x as usize).min(to);
    let in_card: String = row[from..to].iter().collect();
    let first_word = in_card.split_whitespace().next().unwrap().to_string();
    let into = in_card.find(first_word.as_str()).unwrap();
    let x = from as u16 + in_card[..into].chars().count() as u16;
    click(&mut app, x, lines[1]);
    let field = app.side.as_ref().unwrap().field.as_ref().unwrap();
    let at = field.text().find(first_word.as_str()).unwrap();
    assert_eq!(field.caret(), at, "the caret before {first_word}");
}

// ---- Ask on a PDF's page: the page's words the only material, its pages a press away ----

/// The sentence the paper's third page carries, the question's subject.
const SENTENCE: &str = "The study sampled 24 plots after the recount.";

/// A small paper whose third page carries the sentence over a named table.
fn paper() -> Vec<u8> {
    cellix_doc::pdf::text_pages(&[
        vec![(40.0, 100.0, 10.0, "A synthetic paper.")],
        vec![(40.0, 100.0, 10.0, "The discussion follows.")],
        vec![
            (40.0, 100.0, 10.0, "Table 1 reports the counts."),
            (40.0, 130.0, 10.0, SENTENCE),
            (40.0, 160.0, 10.0, "Table 1. Results"),
            (40.0, 190.0, 10.0, "Baseline 0.71"),
            (40.0, 220.0, 10.0, "Method 0.83"),
        ],
    ])
}

/// Opens a PDF and waits until its first page is drawn; later pages are drawn as they come
/// into view.
fn read_pdf(app: &mut App) {
    draw_page(app, 0);
}

/// Waits until a page of the PDF in front is drawn.
fn draw_page(app: &mut App, page: usize) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        app.poll();
        let read = app.pdf_in_front().map(|view| {
            (
                view.ready_page_for_test(page) && view.text_ready(page),
                view.error.clone(),
            )
        });
        if let Some((ready, error)) = read
            && (ready || error.is_some())
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the PDF never drew page {page}:\n{}",
            screen(app).text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Drags across the sentence on the paper's third page, picking its words.
fn pick_sentence(app: &mut App) {
    let area = app.pdf_front_area().unwrap();
    let (x, y, w, h) = app
        .pdf_in_front()
        .unwrap()
        .page_rect(2, area)
        .expect("the third page is drawn");
    let at = |px: f32, py: f32| {
        (
            (x + px / 612.0 * w - 0.5).round() as u16,
            (y + py / 792.0 * h - 0.5).round() as u16,
        )
    };
    let event = |kind, (x, y): (u16, u16)| {
        Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        })
    };
    app.handle(event(MouseKind::Left, at(40.0, 125.0)));
    app.handle(event(MouseKind::Drag, at(285.0, 125.0)));
    app.handle(event(MouseKind::Up, at(285.0, 125.0)));
}

/// Marks a region on the page in front with Alt and a drag, as a figure or a scan's place is
/// marked.
fn mark_region(app: &mut App) {
    let area = app.pdf_front_area().unwrap();
    let (x, y, w, h) = app
        .pdf_in_front()
        .unwrap()
        .page_rect(0, area)
        .expect("the page is drawn");
    let at = |fx: f32, fy: f32| ((x + fx * w) as u16, (y + fy * h) as u16);
    let event = |kind, (x, y): (u16, u16)| {
        Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
        })
    };
    app.handle(event(MouseKind::Left, at(0.2, 0.3)));
    app.handle(event(MouseKind::Drag, at(0.6, 0.5)));
    app.handle(event(MouseKind::Up, at(0.6, 0.5)));
}

/// A question about a passage: Ask is distinct from Comment, the answer cites its page, a
/// press on that page opens it, and the answer kept in the document's Notes outlives the card.
#[test]
fn ask_about_a_passage_cites_its_page_and_keeps_the_answer_in_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    let before = fs::read(&path).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Table 1's baseline is 0.71 (p. 3)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    app.pdf_in_front_mut().unwrap().show_page(3);
    draw_page(&mut app, 2);

    pick_sentence(&mut app);
    // The words stand with Comment and Ask by them; no comment is being written.
    assert!(app.dock.draft.is_none(), "picking words opens no comment");
    let (_, ask) = app.pdf_bar().expect("the buttons by the picked words");
    click(&mut app, ask.x + 1, ask.y);
    let side = app.side.as_ref().expect("Ask's card");
    assert_eq!(side.quote, SENTENCE);
    typed(&mut app, "What baseline does Table 1 report?");
    key(&mut app, Key::Enter);
    answered(&mut app);

    // What the agent was given: the page's words, its baseline row, the number and the
    // question.
    let (_, prompt) = given(dir.path(), "claude", 1);
    assert!(prompt.contains(SENTENCE), "{prompt}");
    assert!(prompt.contains("Baseline 0.71"), "{prompt}");
    assert!(prompt.contains("page 3"), "{prompt}");
    assert!(
        prompt.contains("What baseline does Table 1 report?"),
        "{prompt}"
    );
    let grid = screen(&app);
    assert!(grid.text().contains("baseline is 0.71"), "{}", grid.text());
    // The page the answer cites is a press away: the reader comes to it.
    let card = app.side_card().expect("the answer's card");
    let cited = card
        .evidence()
        .iter()
        .find(|(_, _, why)| *why == Why::Cited)
        .copied()
        .expect("the page it cites");
    assert_eq!(cited.0, 3);
    click(&mut app, cited.1.x + 1, cited.1.y);
    assert!(app.editors[app.active()].pdf.is_some());
    // That page stands whole in the reader, at however far the pages can go.
    let area = app.pdf_front_area().unwrap();
    let view = app.pdf_in_front().unwrap();
    let (_, top, _, tall) = view.page_rect(2, area).expect("page three drawn");
    assert!(
        top + tall > f32::from(area.y + 1) && top < f32::from(area.bottom()),
        "page three is in view: {top} + {tall}"
    );

    // Keep in Notes puts the question and its answer in the document's own entry.
    press(&mut app, "Keep in Notes");
    assert!(app.side.is_none(), "the card goes once it's kept");
    let note = crate::notes::file(dir.path(), &path);
    let kept = fs::read_to_string(&note).expect("the document's Notes");
    assert!(
        kept.contains("Page 3: What baseline does Table 1 report?"),
        "{kept}"
    );
    assert!(kept.contains(&format!("> {SENTENCE}")), "{kept}");
    assert!(
        kept.contains("Table 1's baseline is 0.71 (p. 3)."),
        "{kept}"
    );
    assert_eq!(fs::read(&path).unwrap(), before, "the PDF untouched");

    // A restart: the document's Notes are read back with the answer and its page reference.
    drop(app);
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.open(&path).unwrap();
    app.run(Command::DocumentNotes);
    let kept = app.editor_mut().expect("the Notes tab").buffer.text();
    assert!(
        kept.contains("Page 3: What baseline does Table 1 report?"),
        "{kept}"
    );
    assert!(
        kept.contains("Table 1's baseline is 0.71 (p. 3)."),
        "the saved answer keeps its page: {kept}"
    );
    assert_eq!(fs::read(&path).unwrap(), before, "still untouched");
}

/// Before anything is sent, Ask shows exactly what it will send: the file, the page, the
/// quoted words and the whole page's words. Previewing runs no agent; the prompt that follows
/// carries every word the preview showed.
#[test]
fn ask_previews_exactly_what_it_will_send_before_anything_is_sent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Table 1's baseline is 0.71 (p. 3)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    app.pdf_in_front_mut().unwrap().show_page(3);
    draw_page(&mut app, 2);
    pick_sentence(&mut app);
    let (_, ask) = app.pdf_bar().expect("the buttons by the picked words");
    click(&mut app, ask.x + 1, ask.y);
    typed(&mut app, "What baseline does Table 1 report?");

    // The preview shows the material and sends nothing.
    press(&mut app, "Preview");
    let side = app.side.as_ref().expect("the card");
    assert!(side.preview, "the preview is up");
    let text = screen(&app).text();
    assert!(text.contains("What Ask will send"), "{text}");
    assert!(text.contains("paper.pdf, page 3"), "{text}");
    assert!(text.contains("Quoted words:"), "{text}");
    assert!(
        text.contains("The whole page, as the agent gets it:"),
        "{text}"
    );
    assert_eq!(runs(dir.path(), "claude"), 0, "previewing sends nothing");

    // Esc puts the question back; Ask sends, and the prompt carries the same page's words.
    let page_words = app.pdf_in_front().unwrap().text(2);
    key(&mut app, Key::Esc);
    assert!(!app.side.as_ref().expect("the card").preview);
    assert_eq!(runs(dir.path(), "claude"), 0, "still nothing sent");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (_, prompt) = given(dir.path(), "claude", 1);
    assert!(prompt.contains(&page_words), "the whole page: {prompt}");
    assert!(prompt.contains("paper.pdf"), "{prompt}");
    assert!(prompt.contains("page 3"), "{prompt}");
    assert!(prompt.contains(SENTENCE), "{prompt}");
}

/// A region on a page is sent to an agent that reads pictures as the actual crop of the
/// rendered page, with its page evidence; Preview shows the exact crop before anything is
/// sent, and the prompt carries the same picture and the page's words.
#[test]
fn a_regions_picture_is_previewed_and_sent_with_its_page_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"The figure shows the counts (p. 1)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    mark_region(&mut app);
    let (_, ask) = app.pdf_bar().expect("the buttons by the region");
    click(&mut app, ask.x + 1, ask.y);
    typed(&mut app, "What does this figure show?");
    press(&mut app, "Preview");
    assert_eq!(runs(dir.path(), "claude"), 0, "previewing sends nothing");
    let crop = dir.path().join(".cellix/ask/paper-p1.png");
    assert!(crop.is_file(), "the crop was made");
    assert!(
        fs::read(&crop).unwrap().starts_with(b"\x89PNG"),
        "a real PNG"
    );
    let shown = app.dock.pdf.as_ref().expect("the crop in the pane");
    assert_eq!(shown.path, crop, "the pane shows the exact crop");
    let text = screen(&app).text();
    assert!(text.contains("What Ask will send"), "{text}");
    assert!(text.contains("A region on the page"), "{text}");

    // Back to the question, and sent: the prompt carries the crop and the page's words.
    press(&mut app, "Back");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (_, prompt) = given(dir.path(), "claude", 1);
    assert!(prompt.contains(".cellix/ask/paper-p1.png"), "{prompt}");
    assert!(
        prompt.contains("cropped from the rendered page 1"),
        "{prompt}"
    );
    assert!(prompt.contains("page 1"), "{prompt}");
    assert!(prompt.contains("A synthetic paper."), "{prompt}");
    let text = screen(&app).text();
    assert!(text.contains("The figure shows the counts"), "{text}");
    assert!(
        text.contains("Claude Code"),
        "the agent that saw it: {text}"
    );
}

/// A scan has no words, so an agent that reads pictures is sent the crop of the marked region
/// and answers from it; one that doesn't is answered honestly with no agent.
#[test]
fn a_scans_region_goes_to_an_agent_that_reads_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scanned.pdf");
    fs::write(&path, cellix_doc::pdf::scan_pages(1)).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"The scanned figure plots the counts (p. 1)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    mark_region(&mut app);
    let (_, ask) = app.pdf_bar().expect("the buttons by the region");
    click(&mut app, ask.x + 1, ask.y);
    typed(&mut app, "What does this figure show?");
    press(&mut app, "Preview");
    let crop = dir.path().join(".cellix/ask/scanned-p1.png");
    assert!(crop.is_file(), "the crop was made");
    let text = screen(&app).text();
    assert!(text.contains("This page has no text layer"), "{text}");
    press(&mut app, "Back");
    key(&mut app, Key::Enter);
    answered(&mut app);
    assert_eq!(runs(dir.path(), "claude"), 1, "the agent saw the picture");
    let (_, prompt) = given(dir.path(), "claude", 1);
    assert!(prompt.contains(".cellix/ask/scanned-p1.png"), "{prompt}");
    assert!(prompt.contains("page 1"), "{prompt}");
    let text = screen(&app).text();
    assert!(
        text.contains("The scanned figure plots the counts"),
        "{text}"
    );
    assert!(text.contains("Claude Code"), "{text}");
}

/// An agent that is given words only is told the region's picture isn't sent, and is sent the
/// page's words with the region's page; no crop is made.
#[test]
fn a_region_sent_to_a_words_only_agent_takes_the_text_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "gemini",
        &[
            r#"{"type":"result","subtype":"success","is_error":false,"result":"The page's words name the table (p. 1)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.settings.ask_agent = Some("gemini".to_string());
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    mark_region(&mut app);
    let (_, ask) = app.pdf_bar().expect("the buttons by the region");
    click(&mut app, ask.x + 1, ask.y);
    typed(&mut app, "What does this figure show?");
    press(&mut app, "Preview");
    assert!(
        !dir.path().join(".cellix/ask").exists(),
        "no picture for a words-only agent"
    );
    let text = screen(&app).text();
    assert!(
        text.contains("Words only: the region's picture isn't sent."),
        "{text}"
    );
    press(&mut app, "Back");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let (_, prompt) = given(dir.path(), "gemini", 1);
    assert!(!prompt.contains(".cellix/ask/"), "{prompt}");
    assert!(prompt.contains("A synthetic paper."), "{prompt}");
    assert!(prompt.contains("page 1"), "{prompt}");
}

/// A scan's page has no text layer: the answer says what's missing, no agent is run, and the
/// honest answer can be kept in the document's Notes as anything else is.
#[test]
fn a_scans_page_is_answered_honestly_without_an_agent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scanned.pdf");
    fs::write(&path, cellix_doc::pdf::scan_pages(1)).unwrap();
    let before = fs::read(&path).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    stand_in(dir.path(), "claude", CLAUDE);

    // A region is marked on the scan and a comment written on it.
    mark_region(&mut app);
    let (comment, _) = app.pdf_bar().expect("the buttons by the region");
    click(&mut app, comment.x + 1, comment.y);
    typed(&mut app, "The figure's legend is cut off.");
    key(&mut app, Key::Enter);
    let thread = app.threads.last().expect("a comment").clone();
    let anchors = crate::pdf_anchors::load(dir.path(), &path).unwrap();
    assert_eq!(anchors.len(), 1);
    let anchor = anchors[0].clone();
    assert_eq!(anchor.thread, Some(thread.id));

    // Asked about, the page has no words an agent could read: the card says so and no agent
    // runs.
    app.run(Command::AskPage);
    // The card's purpose is the filled one, where it stands: Keep in Notes, not Dismiss.
    typed(&mut app, "What does this page say about the plots?");
    key(&mut app, Key::Enter);
    let grid = screen(&app);
    assert!(grid.text().contains("no text layer"), "{}", grid.text());
    assert!(
        !grid.text().contains("Claude Code"),
        "no agent answered, so none is named: {}",
        grid.text()
    );
    assert!(
        grid.text().contains("On p. 1"),
        "the page is a place, not something sent: {}",
        grid.text()
    );
    assert!(
        !grid.text().contains("Sent p."),
        "nothing was sent: {}",
        grid.text()
    );
    assert!(
        !grid.text().contains(FOLLOW_UP),
        "no conversation to follow up in: {}",
        grid.text()
    );
    assert_eq!(runs(dir.path(), "claude"), 0, "no agent was run");
    let side = app.side.as_ref().expect("the answer's card");
    assert_eq!(side.phase, Phase::Answered);
    // The card's purpose is the filled one, wherever it stands in its row: Keep in Notes,
    // not Dismiss, though Dismiss is last.
    let card = app.side_card().expect("the answer's card");
    assert_eq!(
        card.filled(),
        Some(KEEP),
        "Keep in Notes is the primary action"
    );
    // The marked region and its comment are untouched, still the place it was made on.
    let kept_anchors = crate::pdf_anchors::load(dir.path(), &path).unwrap();
    assert_eq!(kept_anchors, anchors, "the region is kept as it was");
    assert_eq!(
        app.threads.last().unwrap().text,
        "The figure's legend is cut off."
    );
    let view = app.pdf_in_front().unwrap();
    assert_eq!(
        view.lit,
        Some(anchor.id.clone()),
        "the region stays in view"
    );

    press(&mut app, "Keep in Notes");
    let kept = fs::read_to_string(crate::notes::file(dir.path(), &path)).expect("its Notes");
    assert!(kept.contains("no text layer"), "{kept}");
    assert!(kept.contains("the plots"), "{kept}");
    assert_eq!(
        crate::pdf_anchors::load(dir.path(), &path).unwrap(),
        anchors,
        "and it stays after the answer is kept"
    );
    assert_eq!(fs::read(&path).unwrap(), before, "the PDF untouched");
}

/// The question is sent one page. An answer naming other pages is said to name what it was
/// never sent, not shown as evidence; an answer citing none leaves the sent page as context.
#[test]
fn citations_are_evidence_only_when_the_page_was_sent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"The baseline is given on p. 8, and the method on p. 999."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    app.pdf_in_front_mut().unwrap().show_page(3);
    draw_page(&mut app, 2);
    app.run(Command::AskPage);
    typed(&mut app, "What baseline is used?");
    key(&mut app, Key::Enter);
    answered(&mut app);

    let card = app.side_card().expect("the answer's card");
    let shown: Vec<(usize, Why)> = card
        .evidence()
        .iter()
        .map(|(p, _, why)| (*p, *why))
        .collect();
    assert!(
        shown.iter().all(|(page, _)| *page == 3),
        "only the sent page is a press away: {shown:?}"
    );
    assert!(
        shown.iter().any(|(_, why)| *why == Why::Sent),
        "the sent page stays context"
    );
    assert!(
        !shown.iter().any(|(_, why)| *why == Why::Cited),
        "nothing cited was sent: {shown:?}"
    );
    let text = screen(&app).text();
    assert!(text.contains("not in the page sent"), "{text}");
    assert!(text.contains("p. 8") && text.contains("p. 999"), "{text}");

    // A follow-up whose answer cites nothing: the sent page is still only context.
    fs::write(
        dir.path().join("bin").join("claude.out"),
        format!(
            "{}\n{}\n",
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Table 1 gives no baseline."}"#
        ),
    )
    .unwrap();
    press(&mut app, "Follow Up");
    typed(&mut app, "Does Table 1 give one?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    let card = app.side_card().expect("the answer's card");
    let shown: Vec<(usize, Why)> = card
        .evidence()
        .iter()
        .map(|(p, _, why)| (*p, *why))
        .collect();
    assert!(
        shown
            .iter()
            .all(|(page, why)| *page == 3 && *why == Why::Sent),
        "context alone: {shown:?}"
    );
    let text = screen(&app).text();
    assert!(!text.contains("not in the page sent"), "{text}");
    assert!(text.contains("gives no baseline"), "{text}");
}

/// Notes typed but not saved, an answer kept while they're open, and the note tab's own save
/// after it: the kept answer is written with the typed words, not over them, and both are
/// there when the workspace is opened again.
#[test]
fn keeping_an_answer_joins_notes_open_with_unsaved_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Table 1's baseline is 0.71 (p. 3)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    app.pdf_in_front_mut().unwrap().show_page(3);
    draw_page(&mut app, 2);

    // The document's Notes are open and hold a thought not yet saved.
    app.run(Command::DocumentNotes);
    typed(&mut app, "A thought I haven't saved.");
    app.run(Command::AskPage);
    typed(&mut app, "What baseline does Table 1 report?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    press(&mut app, "Keep in Notes");
    // The tab's own save writes the thought and the answer, not the words from before.
    app.run(Command::Save);

    let note = crate::notes::file(dir.path(), &path);
    let kept = fs::read_to_string(&note).expect("the document's Notes");
    assert!(kept.contains("A thought I haven't saved."), "{kept}");
    assert!(
        kept.contains("Page 3: What baseline does Table 1 report?"),
        "{kept}"
    );
    assert!(
        kept.contains("Table 1's baseline is 0.71 (p. 3)."),
        "{kept}"
    );

    // Reopened, both are still there.
    drop(app);
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.open(&path).unwrap();
    app.run(Command::DocumentNotes);
    let kept = app.editor_mut().expect("the Notes tab").buffer.text();
    assert!(kept.contains("A thought I haven't saved."), "{kept}");
    assert!(
        kept.contains("Table 1's baseline is 0.71 (p. 3)."),
        "{kept}"
    );
}

/// A Notes entry that can't be read is said so, and neither it nor what's beside it is
/// written over: the answer isn't kept anywhere the person can't see.
#[test]
fn an_unreadable_notes_entry_is_not_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper.pdf");
    fs::write(&path, paper()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    stand_in(
        dir.path(),
        "claude",
        &[
            r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Table 1's baseline is 0.71 (p. 3)."}"#,
        ],
    );
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    app.side_path = Some(dir.path().join("bin").into_os_string());
    app.open(&path).unwrap();
    read_pdf(&mut app);
    app.pdf_in_front_mut().unwrap().show_page(3);
    draw_page(&mut app, 2);
    // The Notes entry is there, and can't be read as a note.
    let note = crate::notes::file(dir.path(), &path);
    fs::create_dir_all(note.join("kept")).unwrap();
    fs::write(note.join("kept").join("words.txt"), "existing").unwrap();

    app.run(Command::AskPage);
    typed(&mut app, "What baseline does Table 1 report?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    press(&mut app, "Keep in Notes");

    assert!(app.side.is_some(), "the card stays, saying why");
    let text = screen(&app).text();
    assert!(text.contains("can't be read"), "{text}");
    assert_eq!(
        fs::read_to_string(note.join("kept").join("words.txt")).unwrap(),
        "existing",
        "what was there is untouched"
    );
}

// ---- An answer in Markdown, shown as a page shows it ----

/// An answer as an agent writes one: a heading, a list, inline code, bold, and a table.
const MARKDOWN: &str = "## Two options\n\nIt depends on **the load**:\n\n- Batch the `writes`\n- Stream them\n\n| Mode | Latency | Cost |\n|---|---|---|\n| Batch | High | Low |\n| Stream | Low | High |\n";

/// A stand-in Claude Code whose answer is `answer`, whole.
fn answering(dir: &Path, answer: &str) {
    let result = serde_json::json!({
        "type": "result", "subtype": "success", "is_error": false, "result": answer,
    });
    let init = r#"{"type":"system","subtype":"init","session_id":"md-1","cwd":"/p"}"#;
    stand_in(dir, "claude", &[init, &result.to_string()]);
}

/// Where `word` is on the screen between columns `from` and `to`, if it's there.
fn find_in(grid: &Grid, word: &str, (from, to): (u16, u16)) -> Option<(u16, u16)> {
    (0..grid.height()).find_map(|y| {
        let row: Vec<char> = grid.row_text(y).chars().collect();
        let to = (to as usize).min(row.len());
        let part: String = row[(from as usize).min(to)..to].iter().collect();
        let at = part.find(word)?;
        Some((from + part[..at].chars().count() as u16, y))
    })
}

/// The column `word` starts at on row `y`, between columns `from` and `to`.
fn column_of(grid: &Grid, y: u16, word: &str, (from, to): (u16, u16)) -> Option<u16> {
    let row: String = (grid.row_text(y).chars())
        .skip(from as usize)
        .take((to - from) as usize)
        .collect();
    row.find(word)
        .map(|i| from + row[..i].chars().count() as u16)
}

/// Asserts that the answer's table stands in columns between `from` and `to`: its head and
/// rows each on a row of their own, each column's words starting at one place, no row of the
/// source's pipes and dashes shown, and the table's lines between the columns.
fn shows_the_table(grid: &Grid, inside: (u16, u16)) {
    let text = grid.text();
    assert!(
        !text.contains("|---"),
        "the table's rule as written: {text}"
    );
    assert!(
        !text.contains("| Mode"),
        "the table's pipes as written: {text}"
    );
    let at = |word: &str| {
        find_in(grid, word, inside).unwrap_or_else(|| panic!("{word} isn't shown: {text}"))
    };
    let (mode, latency, cost) = (at("Mode"), at("Latency"), at("Cost"));
    let stream = at("Stream │");
    let batch = (0..stream.1)
        .rev()
        .find_map(|y| column_of(grid, y, "Batch", inside).map(|x| (x, y)))
        .unwrap_or_else(|| panic!("the batch row: {text}"));
    assert!(
        mode.1 == latency.1 && latency.1 == cost.1,
        "the head on one row: {text}"
    );
    assert!(
        mode.1 < batch.1 && batch.1 < stream.1,
        "a row a line: {text}"
    );
    assert_eq!(mode.0, batch.0, "the first column's words line up: {text}");
    assert_eq!(
        batch.0, stream.0,
        "the first column's words line up: {text}"
    );
    // "High" is the second column's word on the batch row and the third's on the stream row;
    // "Low" the other way round.
    let column = |y: u16, word: &str| column_of(grid, y, word, inside);
    assert_eq!(column(batch.1, "High"), Some(latency.0), "{text}");
    assert_eq!(column(stream.1, "Low"), Some(latency.0), "{text}");
    assert_eq!(column(batch.1, "Low"), Some(cost.0), "{text}");
    assert_eq!(column(stream.1, "High"), Some(cost.0), "{text}");
    let head: String = grid.row_text(mode.1);
    assert!(head.contains('│'), "the line between columns: {head}");
}

/// An answer in Markdown shows on the Ask card as the page shows Markdown: its heading without
/// its hashes, its list's items each after a bullet, its bold and code without their marks,
/// and its table in columns, the head over its rows and each column's words lined up. Shown as
/// written, the table was rows of pipes and dashes (the user's report on 0.25.1).
#[test]
fn an_answer_in_markdown_shows_as_a_page_on_the_card() {
    let (dir, mut app) = page();
    answering(dir.path(), MARKDOWN);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    typed(&mut app, "Which way?");
    key(&mut app, Key::Enter);
    let grid = answered(&mut app);
    let card = app.side_card().unwrap().area;
    let inside = (card.x, card.right());
    let text = grid.text();
    let at = |word: &str| {
        find_in(&grid, word, inside).unwrap_or_else(|| panic!("{word} isn't on the card: {text}"))
    };
    let heading = at("Two options");
    // The card's words, row by row.
    let on_card: String = (card.y..card.bottom())
        .map(|y| {
            let row: String = grid.row_text(y).chars().skip(card.x as usize).collect();
            row.chars().take(card.w as usize).collect::<String>() + "\n"
        })
        .collect();
    assert!(
        !on_card.contains("## Two"),
        "the heading's marks: {on_card}"
    );
    assert!(!on_card.contains("**"), "bold's marks: {on_card}");
    assert!(!on_card.contains('`'), "code's marks: {on_card}");
    let (batch, stream) = (at("Batch the writes"), at("Stream them"));
    for item in [batch, stream] {
        let row = grid.row_text(item.1);
        assert!(row.contains('•'), "a list's item after its bullet: {row}");
    }
    assert!(heading.1 < batch.1 && batch.1 < stream.1, "{text}");
    shows_the_table(&grid, inside);
    // The answer is kept as written, Markdown and all, for Copy and Make a Comment.
    let answer = app.side.as_ref().map(|s| s.answer.clone());
    assert_eq!(answer.as_deref().map(str::trim), Some(MARKDOWN.trim()));
}

/// The answer made a comment shows the same in the Comments pane: its table in columns on the
/// card's answer, its heading as on the Ask card. A comment's words read the same in every
/// place they're shown.
#[test]
fn an_answer_in_markdown_made_a_comment_shows_as_a_page_on_its_card() {
    let (dir, mut app) = page();
    answering(dir.path(), MARKDOWN);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    typed(&mut app, "Which way?");
    key(&mut app, Key::Enter);
    answered(&mut app);
    press(&mut app, MAKE_COMMENT);
    let grid = screen(&app);
    let pane = app.dock_panel().expect("the Comments pane");
    let inside = (pane.x, pane.right());
    let text = grid.text();
    assert!(
        find_in(&grid, "Two options", inside).is_some(),
        "the answer's heading on the card: {text}"
    );
    assert!(!text.contains("## Two"), "{text}");
    shows_the_table(&grid, inside);
}

/// A table wider than the card wraps its cells to the card's width, as on a page: every word
/// stays on the card.
#[test]
fn a_tables_cells_wrap_to_the_cards_width() {
    let (dir, mut app) = page();
    let answer = "| Option | What it does | When to use it |\n|---|---|---|\n| Batching the writes together | Groups many small writes into one larger one before it goes to disk | When the load is high and each write is small |\n";
    answering(dir.path(), answer);
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    key(&mut app, Key::Enter);
    let grid = answered(&mut app);
    let card = app.side_card().unwrap().area;
    for word in ["Batching", "together", "Groups", "disk", "small"] {
        let found = find_in(&grid, word, (card.x, card.right()));
        assert!(found.is_some(), "{word} on the card:\n{}", grid.text());
    }
    assert!(!grid.text().contains("|---"), "{}", grid.text());
}

/// A question that wraps in Ask's field stands a line a row, as the card's answer does and as
/// a page's paragraph does: its painted lines are a row apart, no further.
#[test]
fn a_wrapped_question_is_spaced_as_the_cards_words_are() {
    use cellix_render::{FontMeasure, Paint, UNIT};
    let (dir, mut app) = page();
    stand_in(dir.path(), "claude", CLAUDE);
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    select(&mut app, "ICL");
    app.run(Command::AskAgent);
    let words: Vec<String> = (1..=14).map(|n| format!("word{n:02}")).collect();
    typed(&mut app, &words.join(" "));
    let grid = screen(&app);
    let card = app.side_card().unwrap().area;
    let (left, right) = (i32::from(card.x) * UNIT, i32::from(card.right()) * UNIT);
    // The painted words of the field: each line's run of words, by where it stands.
    let mut lines: Vec<f32> = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Text { y, text, x, .. } if text.contains("word") && *x >= left && *x < right => {
                Some(*y as f32 / UNIT as f32)
            }
            _ => None,
        })
        .collect();
    lines.sort_by(f32::total_cmp);
    lines.dedup();
    assert!(
        lines.len() >= 2,
        "the question wraps: {lines:?}\n{}",
        grid.text()
    );
    for pair in lines.windows(2) {
        let apart = pair[1] - pair[0];
        assert!(
            (apart - 1.0).abs() < 0.01,
            "the field's lines {apart} rows apart: {lines:?}"
        );
    }
}

/// Selection, draft, quick question and follow-up through what a person sees,
/// with no dependency on either route's card storage.
#[test]
fn ask_on_selected_words_answers_and_follows_up_in_the_same_window() {
    let (dir, mut app) = page();
    stand_in(dir.path(), "claude", CLAUDE);
    fs::write(dir.path().join("go"), "").unwrap();
    select_word(&mut app, "ICL");
    press(&mut app, "Ask (Alt");
    assert!(screen(&app).text().contains("Explain"));
    press(&mut app, "Simplify");
    let grid = shows(&mut app, "Follow Up");
    assert!(grid.text().contains("In-context"));
    assert!(given(dir.path(), "claude", 1).1.contains("⟦ICL⟧"));
    press(&mut app, "Follow Up");
    typed(&mut app, "In one line?");
    key(&mut app, Key::Enter);
    shows(&mut app, "Follow Up");
    let (args, words) = given(dir.path(), "claude", 2);
    assert!(args.contains(&"--resume".to_string()) && words.contains("In one line?"));
    press(&mut app, "Dismiss");
    assert!(!screen(&app).text().contains("Follow Up"));
}

#[test]
fn ask_on_selected_words_previews_and_makes_a_comment_on_the_page() {
    let (dir, mut app) = page();
    stand_in(dir.path(), "claude", CLAUDE);
    fs::write(dir.path().join("go"), "").unwrap();
    select_word(&mut app, "ICL");
    press(&mut app, "Ask (Alt");
    typed(&mut app, "Which method?");
    press(&mut app, "Preview");
    let text = screen(&app).text();
    assert!(
        text.contains("What Ask will send") && text.contains("The words the question is on: ICL"),
        "{text}"
    );
    assert_eq!(runs(dir.path(), "claude"), 0);
    press(&mut app, "Back");
    assert!(screen(&app).text().contains("Which method?"));
    key(&mut app, Key::Enter);
    shows(&mut app, "Make a Comment");
    press(&mut app, "Make a Comment");
    let text = shows(&mut app, "Check My").text();
    assert!(
        text.contains("Which method?") && text.contains("In-context"),
        "{text}"
    );
    assert!(!text.contains("Make a Comment"));
}
