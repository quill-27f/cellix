//! Which tab an agent's news is taken for, with real processes: its own, by the name Cellix gave
//! it or by its process, and never a namesake's (#367).
#![cfg(unix)]

use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Request};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use super::App;
use super::news_place::{Seen, in_another_terminal};

/// An agent running in no tab here, in a terminal of its own.
struct Outside {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _terminal: Box<dyn MasterPty + Send>,
}

impl Outside {
    fn start() -> Self {
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let mut sleeps = CommandBuilder::new("sleep");
        sleeps.arg("60");
        Self {
            child: pair.slave.spawn_command(sleeps).unwrap(),
            _terminal: pair.master,
        }
    }

    fn id(&self) -> u32 {
        self.child.process_id().unwrap()
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// An agent in no terminal at all, that nothing here started as far as can be seen: as one whose
/// wrapper let go of it, or an editor's.
struct Loose(Child);

impl Loose {
    fn start() -> Self {
        let mut sleeps = Command::new("sleep");
        sleeps.arg("60").stdin(Stdio::null());
        // SAFETY: setsid is all that's called between the fork and the program.
        unsafe {
            sleeps.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        Self(sleeps.spawn().unwrap())
    }
}

impl Drop for Loose {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(dir.path().to_path_buf(), (150, 44));
    (dir, app)
}

/// A Codex tab whose program is a shell running `script`, which no news has come from yet.
fn codex(app: &mut App, script: &str) -> usize {
    app.start_stand_in("Codex", script);
    app.dock.sessions.len() - 1
}

/// The process whose number a script wrote to `file`.
fn written(file: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        if let Some(pid) = text.strip_suffix('\n').and_then(|pid| pid.parse().ok()) {
            return pid;
        }
        assert!(Instant::now() < deadline, "no process in {file:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What a Codex's hook says of `session`, with the name and the process it knows.
fn says(app: &mut App, session: &str, name: &str, pid: Option<u32>, state: AgentState) {
    app.serve(Request::Agent(AgentEvent {
        session: session.into(),
        agent: "Codex".into(),
        state,
        detail: match state {
            AgentState::NeedsYou => "Allow cargo publish?",
            AgentState::Idle => "Finished",
            _ => "Working",
        }
        .into(),
        folder: app.workspace.root().display().to_string(),
        pid,
        transcript: String::new(),
        name: name.into(),
        prompt: String::new(),
        by: None,
    }));
}

fn holds(app: &App, index: usize) -> Option<&str> {
    app.dock.sessions[index].agent_session.as_deref()
}

/// An agent in another terminal has a process and no name of Cellix's: it's never taken for the
/// one tab here of its name, before that tab has said a word or after. News that says neither, as
/// from hooks of before both, still is.
#[test]
fn an_agent_in_another_terminal_never_takes_its_namesakes_tab() {
    let (_dir, mut app) = app();
    let tab = codex(&mut app, "sleep 60");
    let outside = Outside::start();
    let elsewhere = Some(outside.id());
    // Again and again with nothing of the tab's between: what's kept of the first, the last word
    // of any Codex, is no evidence for the next.
    for state in [AgentState::Working, AgentState::NeedsYou, AgentState::Idle] {
        says(&mut app, "outside", "", elsewhere, state);
        assert_eq!(holds(&app, tab), None, "{state:?}: linked to it");
        assert_eq!(app.dock.sessions[tab].mark(), None, "{state:?}: marked");
        assert!(app.inbox.items.is_empty(), "{:?}", app.inbox.items);
        // Nor is it whose transcript the tab shows, or which conversation moves with it.
        assert_eq!(app.agent_word(tab), None, "{state:?}");
    }

    let own = app.dock.sessions[tab].program_pid();
    assert!(own.is_some(), "its program's process");
    says(&mut app, "own", "", own, AgentState::Working);
    assert_eq!(holds(&app, tab), Some("own"));
    says(&mut app, "outside", "", elsewhere, AgentState::Idle);
    assert_eq!(holds(&app, tab), Some("own"), "taken over");
    assert!(app.inbox.items.is_empty(), "{:?}", app.inbox.items);
    let word = app.agent_word(tab).map(|(_, session, _)| session);
    assert_eq!(
        word.as_deref(),
        Some("own"),
        "the last to speak was outside"
    );

    says(&mut app, "unsaid", "", None, AgentState::Working);
    assert_eq!(holds(&app, tab), Some("unsaid"), "all there is to go by");
}

/// An agent in another terminal was left out while it ran, and what it says as it ends comes
/// once its process has gone: it's no less another's, nor is what's kept of it.
#[test]
fn an_agent_outside_that_has_ended_takes_no_tab() {
    let (_dir, mut app) = app();
    let tab = codex(&mut app, "sleep 60");
    let outside = Outside::start();
    let pid = Some(outside.id());
    says(&mut app, "outside", "", pid, AgentState::Working);
    drop(outside);
    assert_eq!(app.agent_word(tab), None, "what's kept of it");
    says(&mut app, "outside", "", pid, AgentState::Idle);
    assert_eq!(holds(&app, tab), None);
    assert!(app.inbox.items.is_empty(), "{:?}", app.inbox.items);
}

/// A closed tab's last news comes late: it names a tab that isn't here, so it's not its
/// namesake's, whether or not it says its process.
#[test]
fn a_closed_tabs_late_news_never_goes_to_its_namesake() {
    let (_dir, mut app) = app();
    let closed = codex(&mut app, "sleep 60");
    codex(&mut app, "sleep 60");
    let name = app.dock.sessions[closed].called().unwrap().to_string();
    let pid = app.dock.sessions[closed].program_pid();
    assert!(app.dock.close(closed), "it closes");
    for pid in [pid, None] {
        says(&mut app, "closed", &name, pid, AgentState::Idle);
        assert_eq!(holds(&app, 0), None, "{pid:?}");
        assert_eq!(app.dock.sessions[0].mark(), None, "{pid:?}");
        assert!(app.inbox.items.is_empty(), "{:?}", app.inbox.items);
    }
}

/// A wrapper runs the agent as its child: without a name its news is still its tab's, by the
/// process over it, though another tab has the same agent.
#[test]
fn an_agent_a_wrapper_runs_is_found_without_a_name() {
    let (dir, mut app) = app();
    codex(&mut app, "sleep 60");
    let file = dir.path().join("child");
    let script = format!("sleep 60 & echo $! > '{}'; wait", file.display());
    let wrapper = codex(&mut app, &script);
    says(
        &mut app,
        "child",
        "",
        Some(written(&file)),
        AgentState::Working,
    );
    assert_eq!(holds(&app, 0), None);
    assert_eq!(holds(&app, wrapper), Some("child"));
}

/// A tab's program can start a wrapper that starts the agent: no agent has spoken for the tab,
/// so the first to is its own, and its question reaches the person. With its name or without,
/// though another tab has the same agent; and a new conversation in it is its own too.
#[test]
fn a_question_through_two_wrappers_is_its_tabs() {
    for named in [true, false] {
        let (dir, mut app) = app();
        codex(&mut app, "sleep 60");
        let file = dir.path().join("agent");
        let wrapper = format!("sleep 60 & echo $! > \"{}\"; wait", file.display());
        let tab = codex(&mut app, &format!("sh -c '{wrapper}' & wait"));
        let name = app.dock.sessions[tab].called().unwrap().to_string();
        let name = if named { name.as_str() } else { "" };
        let agent = Some(written(&file));
        says(&mut app, "first", name, agent, AgentState::NeedsYou);
        assert_eq!(holds(&app, tab), Some("first"), "named: {named}");
        assert_eq!(holds(&app, 0), None);
        let mark = app.dock.sessions[tab].mark();
        assert!(
            matches!(mark, Some(crate::dock::TabMark::NeedsYou { .. })),
            "named: {named}: {mark:?}"
        );
        let asks: Vec<&str> = (app.inbox.items.iter()).map(|w| w.key.as_str()).collect();
        assert_eq!(asks, ["ask:first"], "named: {named}");
        says(&mut app, "cleared", name, agent, AgentState::Working);
        assert_eq!(holds(&app, tab), Some("cleared"), "named: {named}");
    }
}

/// A shell script that runs the hook itself has it name the process over the script, which is
/// over the tab. When the script then becomes the agent, its question is the tab's: what runs
/// the tab's program is no agent that runs this one.
#[test]
fn what_runs_a_tabs_program_is_no_agent_over_it() {
    let (_dir, mut app) = app();
    let tab = codex(&mut app, "sleep 60");
    let name = app.dock.sessions[tab].called().unwrap().to_string();
    let program = app.dock.sessions[tab].program_pid().unwrap();
    let over = crate::hold::parent_of(program);
    assert!(over.is_some(), "the process over the tab's program");
    says(&mut app, "first", &name, over, AgentState::Working);
    assert_eq!(holds(&app, tab), Some("first"));
    says(&mut app, "next", &name, Some(program), AgentState::NeedsYou);
    assert_eq!(holds(&app, tab), Some("next"), "its own program");
    assert!(app.inbox.has("ask:next"), "{:?}", app.inbox.items);
}

/// The same from an agent two wrappers below the program: still nothing in the tab has spoken
/// from over it.
#[test]
fn a_speaker_over_the_tab_proves_no_inner_agent() {
    let (dir, mut app) = app();
    let file = dir.path().join("agent");
    let wrapper = format!("sleep 60 & echo $! > \"{}\"; wait", file.display());
    let tab = codex(&mut app, &format!("sh -c '{wrapper}' & wait"));
    let name = app.dock.sessions[tab].called().unwrap().to_string();
    let program = app.dock.sessions[tab].program_pid().unwrap();
    let over = crate::hold::parent_of(program);
    says(&mut app, "first", &name, over, AgentState::Working);
    let agent = Some(written(&file));
    says(&mut app, "next", &name, agent, AgentState::NeedsYou);
    assert_eq!(holds(&app, tab), Some("next"));
    assert!(app.inbox.has("ask:next"), "{:?}", app.inbox.items);
}

/// Two agents whose hooks give no session id aren't one: each one's news is its own tab's, and a
/// press on the question goes there. No id is no conversation to show or move.
#[test]
fn agents_without_a_session_id_are_told_apart() {
    let (_dir, mut app) = app();
    let place = |app: &App, index: usize| {
        let session = &app.dock.sessions[index];
        let name = session.called().unwrap().to_string();
        (name, session.program_pid())
    };
    let first = codex(&mut app, "sleep 60");
    let (name, pid) = place(&app, first);
    says(&mut app, "", &name, pid, AgentState::Working);
    assert_eq!(app.agent_word(first), None, "no conversation");
    let second = codex(&mut app, "sleep 60");
    let (name, pid) = place(&app, second);
    says(&mut app, "", &name, pid, AgentState::NeedsYou);
    let marks = [first, second].map(|index| app.dock.sessions[index].mark());
    assert_eq!(marks[0], Some(crate::dock::TabMark::Working));
    assert!(
        matches!(marks[1], Some(crate::dock::TabMark::NeedsYou { .. })),
        "{marks:?}"
    );
    app.dock.active = Some(first);
    app.attend("ask:");
    assert_eq!(app.dock.active, Some(second), "the one that asks");
}

/// An agent that a tab's agent runs through a shell has inherited its name: its news doesn't
/// take the tab over, as the one that spoke for the tab runs it; nor without the name. Where
/// the process can't be looked at, the name stands.
#[test]
fn an_agent_run_by_a_tabs_agent_never_takes_the_tab() {
    let (dir, mut app) = app();
    let file = dir.path().join("inner");
    let inner = format!("sleep 60 & echo $! > \"{}\"; wait", file.display());
    let tab = codex(&mut app, &format!("sh -c '{inner}' & wait"));
    let name = app.dock.sessions[tab].called().unwrap().to_string();
    let own = app.dock.sessions[tab].program_pid();
    says(&mut app, "own", &name, own, AgentState::Working);
    assert_eq!(holds(&app, tab), Some("own"));
    for name in [name.as_str(), ""] {
        says(
            &mut app,
            "inner",
            name,
            Some(written(&file)),
            AgentState::Idle,
        );
        assert_eq!(holds(&app, tab), Some("own"), "taken over, by {name:?}");
        assert!(app.inbox.items.is_empty(), "{:?}", app.inbox.items);
    }
    // No system numbers a process this high.
    says(
        &mut app,
        "next",
        &name,
        Some(99_999_999),
        AgentState::Working,
    );
    assert_eq!(holds(&app, tab), Some("next"));
}

/// An agent that's under no tab and in no terminal can't be told from one a tab's wrapper let go
/// of: its question goes to the one tab of its name, never nowhere. Once the tab's own agent has
/// spoken, and runs, the tab isn't the other's, and its own question stands.
#[test]
fn an_agent_that_cant_be_placed_asks_at_the_tab_until_the_tabs_own_has_spoken() {
    let (_dir, mut app) = app();
    let tab = codex(&mut app, "sleep 60");
    let loose = Loose::start();
    let pid = Some(loose.0.id());
    says(&mut app, "loose", "", pid, AgentState::NeedsYou);
    assert_eq!(holds(&app, tab), Some("loose"));
    assert!(app.inbox.has("ask:loose"), "{:?}", app.inbox.items);
    assert_eq!(app.tile_state(), super::TileState::NeedsYou);

    let (_dir, mut app) = self::app();
    let tab = codex(&mut app, "sleep 60");
    let own = app.dock.sessions[tab].program_pid();
    says(&mut app, "own", "", own, AgentState::NeedsYou);
    says(&mut app, "loose", "", pid, AgentState::Idle);
    assert_eq!(holds(&app, tab), Some("own"));
    assert_eq!(app.tile_state(), super::TileState::NeedsYou);
    assert!(app.inbox.has("ask:own"), "{:?}", app.inbox.items);
}

/// A Codex tab whose program started an agent through a shell that has ended since, so nothing
/// over the agent leads to the tab: gives the tab and the agent's process. The program then
/// starts another, whose number it writes to `beside`, and waits for that.
fn orphan(dir: &Path, app: &mut App) -> (usize, u32) {
    let file = dir.join("orphan");
    let script = format!(
        "sh -c 'sleep 60 & echo $! > \"{}\"'; sleep 60 & echo $! > '{}'; wait",
        file.display(),
        dir.join("beside").display()
    );
    let tab = codex(app, &script);
    let pid = written(&file);
    let program = app.dock.sessions[tab].program_pid().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while super::news_place::processes_over(pid).any(|over| over == program) {
        assert!(Instant::now() < deadline, "its parent never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    (tab, pid)
}

/// The process that started an agent in a tab has ended: it's still in the tab's terminal, and
/// its question is the tab's.
#[test]
fn an_agent_whose_parent_ended_still_asks_at_its_tab() {
    let (dir, mut app) = app();
    let (tab, pid) = orphan(dir.path(), &mut app);
    says(&mut app, "orphan", "", Some(pid), AgentState::NeedsYou);
    assert_eq!(holds(&app, tab), Some("orphan"));
    assert!(app.inbox.has("ask:orphan"), "{:?}", app.inbox.items);
}

/// The same once something else in the tab has spoken, and runs: the tab's program, or a wrapper
/// that ran the hook itself. Its terminal is the tab's, which says more than who spoke first.
#[test]
fn an_agent_in_the_tabs_terminal_asks_there_after_another_has_spoken() {
    for by_the_program in [true, false] {
        let (dir, mut app) = app();
        let (tab, pid) = orphan(dir.path(), &mut app);
        let program = app.dock.sessions[tab].program_pid().unwrap();
        let first = if by_the_program {
            program
        } else {
            written(&dir.path().join("beside"))
        };
        let first = Some(first);
        says(&mut app, "first", "", first, AgentState::Working);
        assert_eq!(holds(&app, tab), Some("first"));
        says(&mut app, "orphan", "", Some(pid), AgentState::NeedsYou);
        assert_eq!(holds(&app, tab), Some("orphan"), "{by_the_program}");
        assert!(app.inbox.has("ask:orphan"), "{:?}", app.inbox.items);
        assert_eq!(app.tile_state(), super::TileState::NeedsYou);
    }
}

/// With two tabs of its name open it couldn't be told whose an agent's news was. That's no proof
/// that it's in neither: with the other closed, it asks at the one left.
#[test]
fn news_that_couldnt_be_told_apart_is_no_proof_for_later() {
    let (dir, mut app) = app();
    let (tab, pid) = orphan(dir.path(), &mut app);
    let other = codex(&mut app, "sleep 60");
    says(&mut app, "orphan", "", Some(pid), AgentState::Working);
    assert_eq!((holds(&app, tab), holds(&app, other)), (None, None));
    assert!(app.outsiders.is_empty(), "{:?}", app.outsiders);
    assert!(app.dock.close(other), "it closes");
    says(&mut app, "orphan", "", Some(pid), AgentState::NeedsYou);
    assert_eq!(holds(&app, tab), Some("orphan"));
    assert!(app.inbox.has("ask:orphan"), "{:?}", app.inbox.items);
}

/// What was proven of an agent isn't held against another that has its number and its session
/// id, as where hooks give none and its end was never heard; nor against it in another tab.
#[test]
fn a_number_used_again_inherits_no_proof() {
    let (dir, mut app) = app();
    let (tab, pid) = orphan(dir.path(), &mut app);
    let here = app.dock.sessions[tab].local_id;
    app.outsiders.push(super::news_place::Outsider {
        session: String::new(),
        pid,
        tab: here,
    });
    says(&mut app, "", "", Some(pid), AgentState::NeedsYou);
    assert_eq!(app.dock.sessions[tab].doing, crate::dock::Doing::NeedsYou);
    assert!(app.outsiders.is_empty(), "{:?}", app.outsiders);

    // No system numbers a process this high: one that has gone.
    let (_dir, mut app) = self::app();
    let tab = codex(&mut app, "sleep 60");
    let here = app.dock.sessions[tab].local_id;
    app.outsiders.push(super::news_place::Outsider {
        session: "gone".into(),
        pid: 99_999_999,
        tab: here + 1,
    });
    says(&mut app, "gone", "", Some(99_999_999), AgentState::Idle);
    assert_eq!(holds(&app, tab), Some("gone"), "proven of another tab");
}

/// What proves an agent to be in another terminal, on tables of processes as a system has them:
/// `10` is the agent, `20` the tab's program, `99` Cellix.
#[test]
fn only_a_terminal_known_to_be_another_proves_an_agent_outside() {
    let row = |over: u32, name: &str, terminal: Option<u32>| Seen {
        over: Some(over),
        name: Some(name.into()),
        terminal,
    };
    let tab = (20, row(98, "claude", Some(2)));
    let outside = |rows: &[(u32, Seen)]| {
        let table: HashMap<u32, Seen> = rows.iter().cloned().chain([tab.clone()]).collect();
        let look = |pid| table.get(&pid).cloned().unwrap_or_default();
        in_another_terminal(10, 20, 99, look)
    };
    let mine = (10, row(11, "claude", Some(1)));
    let shell = (11, row(12, "zsh", Some(1)));
    // Terminal.app, whose `login` is root's; and one Cellix started for itself.
    let login = (12, row(13, "login", Some(1)));
    let window = (13, row(1, "Terminal", None));
    assert!(outside(&[
        mine.clone(),
        shell.clone(),
        login.clone(),
        window
    ]));
    assert!(outside(&[(10, row(99, "claude", Some(1)))]));
    // What keeps a terminal for one shown elsewhere, by the names each goes by.
    for keeper in [
        "tmux",
        "tmux: server",
        "SCREEN",
        "zellij",
        "dtach",
        "sshd",
        "containerd-shim",
        "containerd-shim-runc-v2",
    ] {
        let over = (12, row(1, keeper, None));
        assert!(!outside(&[mine.clone(), shell.clone(), over]), "{keeper}");
    }
    // The tab's own terminal, or none: its parent has ended.
    assert!(!outside(&[(10, row(1, "claude", Some(2)))]));
    assert!(!outside(&[(10, row(1, "claude", None))]));
    // Not there, as a container's number for it; and one over it that says nothing.
    assert!(!outside(&[]));
    assert!(!outside(&[mine.clone(), shell.clone()]));
    let nameless = (
        12,
        Seen {
            over: Some(1),
            ..Seen::default()
        },
    );
    assert!(!outside(&[mine, shell, nameless]));
}

/// Two agents speak from a tab's one process, and the first asks: gives the app, and what says
/// more of either.
fn two_in_one() -> (
    tempfile::TempDir,
    App,
    impl Fn(&mut App, &str, &str, AgentState),
) {
    let (dir, mut app) = app();
    let tab = codex(&mut app, "sleep 60");
    let pid = app.dock.sessions[tab].program_pid();
    assert!(pid.is_some(), "its program's process");
    let says = move |app: &mut App, agent: &str, session: &str, state| {
        app.serve(Request::Agent(AgentEvent {
            session: session.into(),
            agent: agent.into(),
            state,
            detail: match state {
                AgentState::NeedsYou => "Allow cargo publish?",
                AgentState::Idle => "Finished",
                _ => "Working",
            }
            .into(),
            folder: app.workspace.root().display().to_string(),
            pid,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
    };
    says(&mut app, "Codex", "asked", AgentState::NeedsYou);
    assert!(app.inbox.has("ask:asked"), "{:?}", app.inbox.items);
    (dir, app, says)
}

/// The rows that ask, once the program has looked again, as it does all the time.
fn asking(app: &mut App) -> Vec<String> {
    app.poll();
    let asks = app.inbox.items.iter().filter(|w| w.kind.needs_you());
    let keys: Vec<String> = asks.map(|w| w.key.clone()).collect();
    assert_eq!(keys.len(), app.needing_you(), "the bell's count: {keys:?}");
    let tile = app.tile_state() == super::TileState::NeedsYou;
    assert_eq!(tile, !keys.is_empty(), "the tile: {keys:?}");
    keys
}

/// A question whose session was left without an answer, by /clear or /resume, can't be answered
/// by anybody: the same agent's news with a new session in that process ends it, though another
/// agent has spoken from there since.
#[test]
fn a_new_session_of_the_agent_that_asked_ends_its_question() {
    for other in [None, Some(AgentState::Working), Some(AgentState::Idle)] {
        for state in [AgentState::Working, AgentState::Idle] {
            let (_dir, mut app, says) = two_in_one();
            if let Some(other) = other {
                says(&mut app, "Gemini CLI", "beside", other);
            }
            assert_eq!(asking(&mut app).len(), 1, "{other:?}");
            says(&mut app, "Codex", "new", state);
            let left = asking(&mut app);
            assert!(left.is_empty(), "{other:?}, {state:?}: {left:?}");
            assert_eq!(holds(&app, 0), Some("new"));
        }
    }
    // Its session's own end, said, does the same.
    let (_dir, mut app, says) = two_in_one();
    says(&mut app, "Codex", "asked", AgentState::Ended);
    says(&mut app, "Gemini CLI", "beside", AgentState::Working);
    assert!(asking(&mut app).is_empty());
}

/// Another agent's news from the process of one that asks ends nothing: the question stands, a
/// press on it goes to its tab, and its answer, by the agent that asked, ends it. A question of
/// the other's own is taken too.
#[test]
fn another_agents_news_from_the_process_leaves_the_question() {
    let (_dir, mut app, says) = two_in_one();
    codex(&mut app, "sleep 60");
    for (session, state) in [
        ("beside", AgentState::Working),
        ("beside", AgentState::Idle),
        ("again", AgentState::Working),
        ("again", AgentState::Ended),
    ] {
        says(&mut app, "Gemini CLI", session, state);
        let asks = asking(&mut app);
        assert_eq!(asks.len(), 1, "{session}, {state:?}: {asks:?}");
        app.dock.active = Some(1);
        app.attend(&asks[0]);
        assert_eq!(app.dock.active, Some(0), "{session}, {state:?}");
    }
    // By the one session id both can have, too.
    says(&mut app, "Gemini CLI", "asked", AgentState::Working);
    assert_eq!(asking(&mut app).len(), 1);
    says(&mut app, "Codex", "asked", AgentState::Working);
    assert!(asking(&mut app).is_empty());
    says(&mut app, "Gemini CLI", "beside", AgentState::NeedsYou);
    assert_eq!(asking(&mut app).len(), 1);
}

/// Both names can come with the one session id, by which all that's kept of an agent goes: the
/// other's word changes nothing then, not even the row, and the one that asked still ends its
/// question, by that session or by a new one.
#[test]
fn another_agents_news_with_the_same_session_leaves_the_question() {
    for next in ["asked", "new"] {
        let (_dir, mut app, says) = two_in_one();
        for state in [AgentState::Working, AgentState::Idle, AgentState::Ended] {
            says(&mut app, "Gemini CLI", "asked", state);
            assert_eq!(asking(&mut app), ["ask:asked"], "{state:?}");
            assert_eq!(app.dock.sessions[0].doing, crate::dock::Doing::NeedsYou);
        }
        says(&mut app, "Codex", next, AgentState::Working);
        assert!(asking(&mut app).is_empty(), "{next}");
        assert_eq!(app.tile_state(), super::TileState::Working);
    }
}
