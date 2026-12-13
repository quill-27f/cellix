//! A folder's broker, as Cellix runs it: `cellix workspace-broker <folder>`, started by the
//! first window that opens the folder, apart from its terminal and its session, so a hang-up
//! or a dropped SSH connection that ends the window leaves it running. It holds the folder's
//! socket (`cellix_agent::route`) for as long as a window is attached or anything the folder
//! left running still runs, and windows that come and go attach to it.
//!
//! It runs the folder's agents' team (`team_core`): their calls to start, message, read and
//! wait for each other are answered here, on sessions that watch each agent's host beside the
//! person's Cellix, so agents keep talking with no window attached. What only a person can
//! answer, whether an agent may start another, goes to the windows; with none, the start's
//! call waits as long as it would for an answer and hears it's still asked, and the ask waits
//! for the next window.

use std::io;
use std::path::Path;

/// Runs the broker for `root`, until nothing is left for it to do.
#[cfg(unix)]
pub fn run(root: &Path) -> io::Result<()> {
    // SAFETY: ignoring a signal has no preconditions. A hang-up is for the terminal's own
    // processes, and this is no longer one.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let folder = crate::hold::folder_of(root);
    let (asked, desk_asked) = std::sync::mpsc::channel();
    let (heard, desk_heard) = std::sync::mpsc::channel();
    let asked = std::sync::Mutex::new(asked);
    let preflight_root = dunce::canonicalize(root)?;
    let own = move |line: &str, peer: Option<u32>| -> Option<cellix_agent::route::Own> {
        use cellix_agent::route::Own;
        let asked = asked.lock().ok()?.clone();
        match line.trim().split_once(' ') {
            Some(("agent", json)) => {
                let (reply, answered) = std::sync::mpsc::channel();
                let call: cellix_agent::team::Asked = serde_json::from_str(json).ok()?;
                asked.send(Asked::Call(call, reply)).ok()?;
                Some(Own::Answer(answered))
            }
            Some(("harness-session", body)) => {
                let (reply, result) = std::sync::mpsc::channel();
                let call = (body.len() <= 2048)
                    .then(|| serde_json::from_str(body).ok())
                    .flatten();
                if let Some(call) = call {
                    asked.send(Asked::Native(call, peer, reply)).ok()?;
                } else {
                    let _ = reply.send(
                        serde_json::json!({"error":"invalid native session request"}).to_string(),
                    );
                }
                Some(Own::Answer(result))
            }
            Some(("harness-leadership", "read")) => {
                let (reply, result) = std::sync::mpsc::channel();
                let answer = crate::harness_revisions::leadership::inspect(&preflight_root, None)
                    .unwrap_or_else(|e| serde_json::json!({"error":e.to_string()}));
                let _ = reply.send(answer.to_string());
                Some(Own::Answer(result))
            }
            Some(("harness-start", grant)) => {
                // The route runs each connection off the desk. A model-discovery timeout
                // must not interrupt lifecycle hooks, clients, or interactive terminals.
                let (reply, result) = std::sync::mpsc::channel();
                let prepare = crate::harness_revisions::lead_start::prepare(
                    &preflight_root,
                    grant,
                    |start| {
                        asked
                            .send(Asked::Lead(start, reply.clone()))
                            .map_err(|_| io::Error::other("workspace desk unavailable"))
                    },
                );
                if let Err(e) = prepare {
                    let _ = reply.send(crate::harness_revisions::lead_start::reply(Err(e)));
                }
                Some(Own::Answer(result))
            }
            Some(("harness-preflight", id)) => {
                let (reply, result) = std::sync::mpsc::channel();
                let answer = match crate::harness_revisions::preflight(&preflight_root, id) {
                    Ok(preflight) => serde_json::json!(preflight),
                    Err(e) => serde_json::json!({"dispatch_allowed":false, "error":e.to_string()}),
                };
                let _ = reply.send(answer.to_string());
                Some(Own::Answer(result))
            }
            Some(("event", json)) => {
                let event: cellix_agent::AgentEvent = serde_json::from_str(json).ok()?;
                let _ = asked.send(Asked::Event(event));
                Some(Own::Pass)
            }
            _ => None,
        }
    };
    let desk = cellix_agent::route::Desk {
        own: Box::new(own),
        heard,
    };
    let (root, held) = (root.to_path_buf(), folder.clone());
    cellix_agent::route::serve(
        &root.clone(),
        move || !crate::hold::left_running(&held).is_empty(),
        Some(desk),
        move |windows| {
            std::thread::spawn(move || {
                desk::Desk::new(root, folder, windows).run(&desk_asked, &desk_heard);
            });
        },
    )
}

#[cfg(not(unix))]
pub fn run(_root: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a folder's broker needs Unix",
    ))
}

/// What reaches the desk from agents, their hooks and the CLI.
#[cfg(unix)]
enum Asked {
    Call(cellix_agent::team::Asked, std::sync::mpsc::Sender<String>),
    Event(cellix_agent::AgentEvent),
    Native(
        crate::harness_revisions::scheduler::Request,
        Option<u32>,
        std::sync::mpsc::Sender<String>,
    ),
    Lead(
        crate::harness_revisions::lead_start::Prepared,
        std::sync::mpsc::Sender<String>,
    ),
}

#[cfg(unix)]
mod desk {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::{Duration, Instant};

    use cellix_agent::route::{Heard, Note, Windows, Word};

    use super::Asked;
    use crate::dock::{Gone, Session};
    use crate::hold::{Held, Job};
    use crate::team_core::{Effect, Start, Team};
    use crate::theme::Theme;

    /// How often the desk looks at its sessions with nothing come in.
    const TICK: Duration = Duration::from_millis(50);
    /// How often it looks for sessions started elsewhere, by a window.
    const LOOK: Duration = Duration::from_millis(500);
    /// Lines of what a member showed kept once it has gone.
    const GONE_LINES: usize = 400;

    pub(super) struct Desk {
        root: PathBuf,
        folder: PathBuf,
        windows: Windows,
        team: Team,
        sessions: Vec<Session>,
        native_handoff: std::sync::Arc<std::sync::atomic::AtomicBool>,
        theme: Theme,
        looked: Option<Instant>,
        /// The cards waiting on the person, by key, as the windows were told of them.
        cards: HashMap<String, Note>,
    }

    impl Desk {
        pub(super) fn new(root: PathBuf, folder: PathBuf, windows: Windows) -> Self {
            Self {
                root,
                folder,
                windows,
                team: Team::default(),
                sessions: Vec::new(),
                native_handoff: Default::default(),
                theme: Theme::default(),
                looked: None,
                cards: HashMap::new(),
            }
        }

        pub(super) fn run(mut self, asked: &Receiver<Asked>, heard: &Receiver<Heard>) {
            loop {
                match asked.recv_timeout(TICK) {
                    Ok(asked) => self.take(asked),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                while let Ok(asked) = asked.try_recv() {
                    self.take(asked);
                }
                while let Ok(heard) = heard.try_recv() {
                    self.hear(heard);
                }
                self.look();
                self.poll();
            }
        }

        fn take(&mut self, asked: Asked) {
            // Sessions started since the last look are known before a call names them.
            self.looked = None;
            self.look();
            for session in &mut self.sessions {
                session.poll(&self.theme);
            }
            match asked {
                Asked::Call(call, reply) => {
                    let root = self.root.clone();
                    self.team.team_call(&mut self.sessions, &root, call, reply);
                }
                Asked::Native(call, peer, reply) => {
                    crate::harness_revisions::scheduler::serve(
                        &self.root,
                        &self.sessions,
                        call,
                        peer,
                        self.native_handoff.clone(),
                        reply,
                    );
                }
                Asked::Lead(start, reply) => {
                    let answer = self.open_lead(start);
                    let _ = reply.send(crate::harness_revisions::lead_start::reply(answer));
                }
                Asked::Event(mut event) => {
                    event.agent = crate::agents::tab_name(&event.agent).to_string();
                    self.team.heard_from(&mut self.sessions, &event);
                }
            }
            self.effects();
        }

        fn hear(&mut self, heard: Heard) {
            match heard {
                Heard::Word(Word::Typed {
                    name,
                    ago_ms,
                    draft,
                }) => {
                    let at = Instant::now().checked_sub(Duration::from_millis(ago_ms));
                    let named = |s: &&mut Session| s.called() == Some(name.as_str());
                    if let Some(session) = self.sessions.iter_mut().find(named) {
                        session.typed.last = at;
                        session.typed.draft = draft;
                    }
                }
                Heard::Word(Word::Consent { key, choice }) => {
                    // Only the card in front is answered: it's the one the windows show.
                    if self.team.front_card().as_deref() == Some(key.as_str()) {
                        self.team.consent_answered(&mut self.sessions, &choice);
                        self.effects();
                    }
                }
                Heard::Windows { count, always } => {
                    self.team.always |= always;
                    if count == 0 {
                        // Nobody is typing anywhere now: what waited on them goes in.
                        for session in &mut self.sessions {
                            session.typed.last = None;
                            session.typed.draft = 0;
                        }
                    } else {
                        // A window that just came hears what still asks the person.
                        for note in self.cards.values() {
                            self.windows.tell_all(note);
                        }
                    }
                }
            }
        }

        /// Watches each member session left running in the folder that it doesn't yet, as one
        /// a window started, or one that ran before this broker.
        fn look(&mut self) {
            if self.looked.is_some_and(|at| at.elapsed() < LOOK) {
                return;
            }
            self.looked = Some(Instant::now());
            for (name, socket) in crate::hold::left_running(&self.folder) {
                let known = |s: &Session| s.socket().is_some_and(|known| known == socket);
                if self.sessions.iter().any(known) {
                    continue;
                }
                // Members, and the person's terminals, which agents may read.
                let Some(job) = crate::hold::job_beside(&socket) else {
                    continue;
                };
                let terminal = job.member.is_none() && job.name == crate::agents::SHELL.0;
                if job.member.is_none() && !terminal {
                    continue;
                }
                let Ok(held) = Held::connect(&socket) else {
                    continue;
                };
                if let Ok(mut session) = Session::watch(&name, held) {
                    session.tabbed = job.member.as_ref().is_none_or(|m| m.parent.is_none());
                    session.member = job.member;
                    self.sessions.push(session);
                }
            }
        }

        fn poll(&mut self) {
            let folder = self.root.display().to_string();
            for index in 0..self.sessions.len() {
                self.sessions[index].poll(&self.theme);
                // What a program says of itself is what other agents go by, as its hooks.
                let reports = std::mem::take(&mut self.sessions[index].reports);
                for (report, _) in reports {
                    if !report.id.is_empty() {
                        continue;
                    }
                    let clear = report.word == crate::program::Word::Clear;
                    let tab = self.sessions[index].name.clone();
                    let name = crate::program::name_of(&report.app, &tab);
                    let event = crate::program::event(&report, &tab, &name, &folder);
                    self.team
                        .heard_report(&mut self.sessions, index, &event, clear);
                }
            }
            // A member whose program ended is gone, with what it last showed.
            let mut gone = Vec::new();
            let mut index = 0;
            while index < self.sessions.len() {
                if !self.sessions[index].exited {
                    index += 1;
                    continue;
                }
                let session = self.sessions.remove(index);
                if let Some(member) = session.member.clone() {
                    let mut lines = session.lines();
                    while lines.last().is_some_and(|l| l.trim().is_empty()) {
                        lines.pop();
                    }
                    lines.drain(..lines.len().saturating_sub(GONE_LINES));
                    gone.push(Gone {
                        member,
                        lines,
                        transcript: session.transcript.as_ref().map(|(_, p)| p.clone()),
                        exited: true,
                    });
                }
            }
            self.team.poll_team(&mut self.sessions, gone);
            self.effects();
        }

        /// Does what the team left for whoever holds it: the windows show and ask what only a
        /// person can see and answer, and a start is started here.
        fn effects(&mut self) {
            loop {
                let effects = self.team.take_effects();
                if effects.is_empty() {
                    return;
                }
                for effect in effects {
                    match effect {
                        Effect::Say(text) => self.windows.tell_all(&Note::Said { text }),
                        Effect::Asking {
                            key,
                            title,
                            detail,
                            session,
                            caller,
                            start,
                        } => {
                            let note = Note::Consent {
                                key: key.clone(),
                                title,
                                detail,
                                session,
                                caller,
                                start: serde_json::to_value(&start).unwrap_or_default(),
                            };
                            self.windows.tell_all(&note);
                            self.cards.insert(key, note);
                        }
                        Effect::Answered(key) => {
                            self.cards.remove(&key);
                            self.windows.tell_all(&Note::Unasked { key });
                        }
                        Effect::KeepAlways => self.windows.tell_all(&Note::Always { on: true }),
                        Effect::Launch(start) => {
                            let started = self.launch(&start);
                            self.team.launched(&mut self.sessions, &start.name, started);
                        }
                    }
                }
            }
        }

        fn open_lead(
            &mut self,
            prepared: crate::harness_revisions::lead_start::Prepared,
        ) -> std::io::Result<String> {
            use crate::harness_revisions::lead_start::{State, name, transition};
            let revision = prepared.revision.as_str();
            let token = prepared.token.as_str();
            let cli = prepared.cli;
            let name = name(revision);
            if self
                .sessions
                .iter()
                .any(|s| !s.exited && s.called().is_some_and(|id| id.starts_with("harness-lead-")))
            {
                let reason =
                    "A harness lead tab is already open. Inspect the existing session in Agents.";
                crate::harness_revisions::lead_start::blocked(&self.root, revision, token, reason)?;
                return Err(std::io::Error::other(reason));
            }
            // Its role, and to look at its inbox now: with nothing there, it finds the next
            // work and pins it for the person to give out.
            let turn = crate::harness_revisions::roles::first_turn(&self.root, revision).ok();
            let start = Start {
                name: name.clone(),
                kind: cli.program().into(),
                program: vec![cli.program().into()],
                folder: self.root.clone(),
                task_arg: turn.is_some(),
                task: turn,
                parent: None,
                outlive: true,
                by: "You".into(),
                tab: None,
                place: None,
                env: vec![format!("CELLIX_HARNESS_REVISION={revision}")],
            };
            if let Err(e) = transition(&self.root, revision, token, State::Checking, State::Opening)
            {
                let _ = crate::harness_revisions::lead_start::blocked(
                    &self.root,
                    revision,
                    token,
                    &e.to_string(),
                );
                return Err(e);
            }
            let socket = self
                .launch_program(&start, Some(prepared.program))
                .map_err(|e| {
                    std::io::Error::other(format!(
                        "Opening the native lead is unconfirmed: {e}. Check the Agents panel."
                    ))
                })?;
            crate::harness_revisions::lead_start::opened(&self.root, revision, token, &socket)?;
            Ok(format!(
                "Opened {name} in the workspace. Native login mode was confirmed. It was given its role and looks at its inbox first; with nothing there, it pins the next work for you to give out here."
            ))
        }

        /// Starts what a run asked, held by a host of its own as a window starts it, and
        /// watches it; the windows show it.
        fn launch(&mut self, start: &Start) -> std::io::Result<()> {
            self.launch_program(start, None).map(|_| ())
        }

        fn launch_program(
            &mut self,
            start: &Start,
            native: Option<crate::harness_discovery::NativeProgram>,
        ) -> std::io::Result<PathBuf> {
            let path = native
                .as_ref()
                .map(|n| n.search_path.clone())
                .unwrap_or_else(|| std::env::var_os("PATH").unwrap_or_default());
            let (display, mut env, mut argv) = if start.agent() {
                let (env, argv) = crate::app::launch_line(&start.kind, None, &path, None);
                let display = crate::agents::display_name(&start.kind).to_string();
                (display, env, argv)
            } else {
                let mut env = Vec::new();
                let own = crate::hold::own_program()?;
                if let Some(folder) = own.parent()
                    && let Some(path) = crate::app::path_with(folder, &path)
                {
                    env.push(format!("PATH={path}"));
                }
                (start.name.clone(), env, start.program.clone())
            };
            if let Some(native) = native {
                argv[0] = native
                    .executable
                    .into_os_string()
                    .into_string()
                    .map_err(|_| std::io::Error::other("native executable path must be UTF-8"))?;
                let own = crate::hold::own_program()?;
                let folder = own
                    .parent()
                    .ok_or_else(|| std::io::Error::other("missing Cellix binary directory"))?;
                let clean = crate::app::path_with(folder, &path)
                    .ok_or_else(|| std::io::Error::other("invalid native search path"))?;
                env.retain(|entry| !entry.starts_with("PATH="));
                env.push(format!("PATH={clean}"));
                let auth: &[&str] = match start.kind.as_str() {
                    "codex" => &[
                        "-c",
                        r#"forced_login_method="chatgpt""#,
                        "-c",
                        r#"model_provider="openai""#,
                    ],
                    "claude" => &["--settings", r#"{"forceLoginMethod":"claudeai"}"#],
                    _ => return Err(std::io::Error::other("unsupported native lead")),
                };
                argv.extend(auth.iter().map(|arg| (*arg).to_owned()));
            }
            // The work went in with the start itself, as its last argument: Claude Code
            // takes its first prompt that way (`team_core::Start::task_arg`).
            if start.task_arg {
                argv.extend(start.task.clone());
            }
            env.push(format!("{}={}", cellix_agent::team::NAME_VAR, start.name));
            env.extend(start.env.iter().cloned());
            // The folder's window answers terminal-browser for the side pane it shows this in.
            let browsers = crate::browser_socket::path_for(&self.root);
            env.push(format!(
                "{}={}",
                crate::browser_socket::VAR,
                browsers.display()
            ));
            let member = crate::hold::Member {
                name: start.name.clone(),
                kind: start.kind.clone(),
                parent: start.parent.clone(),
                outlive: start.outlive,
            };
            let job = Job {
                name: display.clone(),
                argv,
                env,
                folder: start.folder.clone(),
                size: (100, 30),
                pixels: (0, 0),
                member: Some(member.clone()),
            };
            // Its own program as it is now: this broker may have run since before an upgrade
            // took away the file it was started from.
            let held = crate::hold::start(&crate::hold::own_program()?, &self.folder, &job)?;
            let socket = held.socket.clone();
            let mut session = Session::watch(&display, held)?;
            session.tabbed = member.parent.is_none();
            session.member = Some(member);
            self.sessions.push(session);
            self.windows.tell_all(&Note::Joined {
                socket: socket.clone(),
            });
            Ok(socket)
        }
    }
}

/// Starts `root`'s broker in a session of its own, as a host is started, so nothing that ends
/// this window's terminal reaches it. It answers on the folder's socket a moment later.
#[cfg(unix)]
pub fn launch(root: &Path) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut command = Command::new(crate::hold::own_program()?);
    command
        .arg("workspace-broker")
        .arg(root)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: fork, _exit and setsid are async-signal-safe, and this runs in the child before
    // it execs. The child forks again and ends at once, so the broker is no child of this
    // window's: a thread of the window's waiting on it held the window's own end until the
    // broker ended, seconds after a stop, on macOS. The broker is the system's to reap.
    unsafe {
        command.pre_exec(|| {
            match libc::fork() {
                -1 => return Err(io::Error::last_os_error()),
                0 => {}
                _ => libc::_exit(0),
            }
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            // Nothing the window had open goes with it but what it's given, nulls: a handle
            // on a terminal the window inherited, as on the SSH session's, would keep that
            // terminal from hanging up for as long as the broker runs.
            let mut most = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            let most = if libc::getrlimit(libc::RLIMIT_NOFILE, &mut most) == 0 {
                most.rlim_cur.min(65_536) as libc::c_int
            } else {
                1024
            };
            for fd in 3..most {
                libc::close(fd);
            }
            Ok(())
        });
    }
    // The child between, which ends as soon as it has forked.
    command.spawn()?.wait()?;
    Ok(())
}

/// Whether a window here attaches to a broker, or serves the folder itself as Cellix did
/// before brokers: `CELLIX_NO_BROKER=1` asks for that, and Windows has no broker yet.
pub fn wanted() -> bool {
    cfg!(unix) && std::env::var_os("CELLIX_NO_BROKER").is_none_or(|v| v.is_empty() || v == "0")
}
