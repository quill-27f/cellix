//! Work handed to another machine (`cellix::handoff`): the real binary on both sides, the
//! other machine stood in for by an `ssh` that runs what it's given under a home of its own,
//! with its own cache, its own agents and its own copy of the project. What SSH itself does is
//! the one thing not real.

use super::{Screen, WAIT, cell_of};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// This machine and the other one, as a test has them.
pub(super) struct Machines {
    /// This machine's home, with the project in it as `proj`.
    pub local: tempfile::TempDir,
    /// The other machine's home, under /tmp so its sockets' paths stay short.
    pub remote: tempfile::TempDir,
    /// Programs on this machine's PATH: the stand-in `ssh`, and agents here.
    pub bin: tempfile::TempDir,
}

fn executable(path: &Path, script: &str) {
    crate::test_program::write_program(path, script).unwrap();
}

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A stand-in agent: says what it was started with and where, then answers each line typed
/// at it. `change` makes it write a file in its folder, as an agent's work would.
fn agent_script(name: &str, place: &str) -> String {
    format!(
        "#!/bin/sh\necho \"$*\" >> \"$HOME/{name}-args\"\n\
         echo \"stand-in {name} on {place} pid $$ args $*\"\n\
         while IFS= read -r line; do\n\
           if [ \"$line\" = change ]; then echo made on {place} > remote-note.txt; echo \"made the change\"; \
           else echo \"got: $line\"; fi\n\
         done\n"
    )
}

impl Machines {
    pub(super) fn new() -> Self {
        let local = tempfile::tempdir().unwrap();
        let remote = tempfile::Builder::new()
            .prefix("cxr")
            .tempdir_in("/tmp")
            .unwrap();
        let bin = tempfile::tempdir().unwrap();
        let project = local.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("hello.txt"), "hello from a file\n").unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["add", "."]);
        git(&project, &["commit", "-q", "-m", "First"]);
        let there = remote.path().join("proj");
        let cloned = Command::new("git")
            .args(["clone", "-q"])
            .arg(&project)
            .arg(&there)
            .status()
            .unwrap();
        assert!(cloned.success());
        // The other machine's agents and its PATH: Cellix as built, and git.
        let remote_bin = remote.path().join("bin");
        std::fs::create_dir_all(&remote_bin).unwrap();
        executable(&remote_bin.join("claude"), &agent_script("claude", "box"));
        let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
        let remote_path = format!(
            "{}:{}:/usr/bin:/bin",
            remote_bin.display(),
            cellix.display()
        );
        let log = bin.path().join("ssh-log");
        // SSH stood in for: its options passed over, then what it's given run by a shell of
        // the other machine, with nothing of this one's environment. Only `box` is reached.
        let ssh = format!(
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -o|-l|-p|-i) shift 2 ;; -*) shift ;; \
             *) break ;; esac; done\n\
             dest=$1; shift\necho \"$dest $*\" >> '{log}'\n\
             [ \"$dest\" = box ] || {{ echo \"ssh: Could not resolve hostname $dest\" >&2; exit 255; }}\n\
             exec env -i HOME='{home}' PATH='{path}' XDG_CACHE_HOME='{home}/.cache' \
             TERM=\"${{TERM:-dumb}}\" SHELL=/bin/sh sh -c \"$*\"\n",
            log = log.display(),
            home = remote.path().display(),
            path = remote_path,
        );
        executable(&bin.path().join("ssh"), &ssh);
        executable(&bin.path().join("claude"), &agent_script("claude", "here"));
        std::fs::create_dir_all(local.path().join(".ssh")).unwrap();
        std::fs::write(
            local.path().join(".ssh/config"),
            "Host box\n  HostName 10.0.0.9\n",
        )
        .unwrap();
        Self { local, remote, bin }
    }

    pub(super) fn project(&self) -> PathBuf {
        dunce::canonicalize(self.local.path().join("proj")).unwrap()
    }

    pub(super) fn remote_project(&self) -> PathBuf {
        self.remote.path().join("proj")
    }

    /// PATH here: the stand-ins first, then Cellix as built.
    pub(super) fn path(&self) -> PathBuf {
        let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
        let joined = std::env::join_paths([
            self.bin.path(),
            cellix,
            Path::new("/usr/bin"),
            Path::new("/bin"),
        ])
        .unwrap();
        PathBuf::from(joined)
    }

    /// `cellix` here, in the project, with this machine's home.
    pub(super) fn cellix(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .args(args)
            .current_dir(self.project())
            .env("HOME", self.local.path())
            .env("PATH", self.path())
            .env("XDG_CONFIG_HOME", self.local.path().join(".config"))
            .env("XDG_CACHE_HOME", super::test_cache(&self.project()))
            .env_remove("CELLIX_HELD")
            .env_remove("CELLIX_AGENT");
        command
    }

    /// What the other machine's stand-in agent was started with, a line each time.
    pub(super) fn remote_args(&self, name: &str) -> String {
        std::fs::read_to_string(self.remote.path().join(format!("{name}-args"))).unwrap_or_default()
    }

    pub(super) fn wait_remote_args(&self, name: &str, wanted: &str) -> String {
        let deadline = Instant::now() + WAIT;
        loop {
            let said = self.remote_args(name);
            if said.contains(wanted) {
                return said;
            }
            assert!(
                Instant::now() < deadline,
                "{name} there never had {wanted:?}: {said:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Machines {
    fn drop(&mut self) {
        // Whatever the other machine's hosts still hold goes with the test.
        for folder in [self.remote.path(), self.local.path()] {
            let _ = Command::new("pkill")
                .args(["-f", &folder.display().to_string()])
                .status();
        }
        let _ = Command::new("pkill")
            .args([
                "-f",
                &format!("session-host {}", super::test_cache(&self.project())),
            ])
            .status();
    }
}

/// Presses at the words `text`, a column in.
fn press(screen: &mut Screen, text: &str) {
    let (x, y) =
        cell_of(screen, text).unwrap_or_else(|| panic!("no {text}:\n{}", screen.contents()));
    let x = x + 1;
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
}

/// A right press at the words `text`.
fn right_press(screen: &mut Screen, text: &str) {
    let (x, y) =
        cell_of(screen, text).unwrap_or_else(|| panic!("no {text}:\n{}", screen.contents()));
    let x = x + 1;
    screen.send(format!("\x1b[<2;{x};{y}M\x1b[<2;{x};{y}m").as_bytes());
}

/// An agent's plan waits in Cellix here; Approve on… beside Approve lists the person's machines,
/// and a press on one sends the plan there. Claude Code starts on that machine, in its copy of
/// the project, told to carry out the plan Cellix wrote into the project there, and a tab here
/// shows it over SSH, named with the machine: what's typed in the tab reaches it there. The
/// agent here hears the plan was approved and sent, and not to do it. Review Changes from the
/// machine then brings what the agent changed there here, as a commit in Review.
#[test]
fn a_plan_runs_on_another_machine_from_where_it_was_approved() {
    let machines = Machines::new();
    let root = machines.project();
    std::fs::write(
        root.join("plan.md"),
        "# Add a note\n\nWrite remote-note.txt.\n",
    )
    .unwrap();
    let home = machines.local.path().to_path_buf();
    let path = machines.path();
    let cache = PathBuf::from(super::test_cache(&root));
    let env = [
        ("HOME", home.as_path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.as_path()),
        ("TMUX", Path::new("")),
    ];
    let mut screen = approve_on_box(&machines, &env, false);
    screen.send(b"change\r");
    screen.wait_for("made the change");
    assert!(machines.remote_project().join("remote-note.txt").is_file());
    // Its changes there, read here as a commit.
    right_press(&mut screen, "box · Cl");
    screen.wait_for("Review Changes from box");
    press(&mut screen, "Review Changes from box");
    screen.wait_for("remote-note.txt");
    screen.wait_for("What changed");
    screen.wait_for("Showing what changed on box");
    // Stopping here stops only the tab: the agent runs on there, and Cellix opened again offers
    // to connect to it, which shows it as it was.
    quit_stopping(&mut screen);
    let mut again = Screen::start_with(&root, &["hello.txt"], &env);
    again.wait_for("Not connected to box");
    again.wait_for("Claude Code is still running on box");
    assert!(
        !again.contents().contains("Resume 1 Session"),
        "nothing here stopped"
    );
    press(&mut again, "Reconnect");
    again.wait_for("got: hello there");
    again.send(b"still there\r");
    again.wait_for("got: still there");
    quit_stopping(&mut again);
}

/// The state window keeps its own tab selected until the person opens
/// the plan. Only the requesting window should switch to the new terminal.
#[test]
fn the_state_plan_menu_sends_the_reviewed_text_and_opens_the_remote_terminal() {
    let machines = Machines::new();
    let root = machines.project();
    std::fs::write(
        root.join("plan.md"),
        "# Add a note\n\nWrite remote-note.txt.\n",
    )
    .unwrap();
    let path = machines.path();
    let cache = PathBuf::from(super::test_cache(&root));
    let env = [
        ("HOME", machines.local.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.as_path()),
        ("TMUX", Path::new("")),
        ("CELLIX_STATE", Path::new("on")),
    ];
    let mut screen = approve_on_box(&machines, &env, true);
    quit_stopping(&mut screen);
}

fn approve_on_box(machines: &Machines, env: &[(&str, &Path)], state: bool) -> Screen {
    let root = machines.project();
    let mut screen = Screen::start_with(&root, &["hello.txt"], env);
    screen.wait_for("hello from a file");
    // The agent here sends its plan, and waits for the verdict.
    let waiting = machines
        .cellix(&["plan", "plan.md"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    if state {
        screen.wait_for("Review plan");
        press(&mut screen, "Review plan");
    }
    screen.wait_for("Approve on…");
    if state {
        std::thread::sleep(Duration::from_millis(350));
    }
    press(&mut screen, "Approve on…");
    screen.wait_for("box");
    if state {
        std::thread::sleep(Duration::from_millis(350));
    }
    press(&mut screen, "box");
    screen.wait_for("stand-in claude on box");
    let said = machines.wait_remote_args("claude", "Carry out the approved plan");
    assert!(said.contains(".cellix/plans/001.md"), "{said}");
    let plan = std::fs::read_to_string(machines.remote_project().join(".cellix/plans/001.md"));
    assert!(plan.unwrap().contains("Write remote-note.txt."));
    // The agent here was answered: approved, sent, not to be done here.
    let verdict = waiting.wait_with_output().unwrap();
    let words = String::from_utf8_lossy(&verdict.stdout);
    assert!(!verdict.status.success(), "{words}");
    assert!(words.contains("Approved, and sent to box"), "{words}");
    assert!(
        root.join(".cellix/plans/001.md").is_file(),
        "kept here as approved"
    );
    // State windows on this PTY use the basic console's ASCII controls.
    screen.wait_for(if state {
        "box . Claude Code"
    } else {
        "box · Cl"
    });
    // What's typed in the tab reaches the agent there.
    screen.send(b"hello there\r");
    screen.wait_for("got: hello there");
    screen
}

/// Quits, stopping what runs here where it asks.
pub(super) fn quit_stopping(screen: &mut Screen) {
    screen.send(b"\x11"); // Ctrl+Q
    let deadline = Instant::now() + WAIT;
    while screen.child.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "still running:\n{}",
            screen.contents()
        );
        if let Some(words) = ["Stop and Quit", "Close Here Only"]
            .into_iter()
            .find(|w| cell_of(screen, w).is_some())
        {
            press(screen, words);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `cellix plan send <machine>` from a terminal, with no Cellix open here: the last plan
/// approved here runs there, and it says how to watch it. Where the other machine hasn't the
/// branch, or can't be reached, it says so plainly and starts nothing.
#[test]
fn plan_send_runs_the_approved_plan_there_or_says_why_not() {
    let machines = Machines::new();
    let root = machines.project();
    std::fs::create_dir_all(root.join(".cellix/plans")).unwrap();
    std::fs::write(root.join(".cellix/plans/001.md"), "# Old\n").unwrap();
    std::fs::write(root.join(".cellix/plans/002.md"), "# Tidy the readme\n").unwrap();
    let out = machines.cellix(&["plan", "send", "box"]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{said} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        said.contains("Claude Code is carrying out the plan on box, in ~/proj."),
        "{said}"
    );
    assert!(
        said.contains("Watch it from here with: ssh -t box cellix attach"),
        "{said}"
    );
    machines.wait_remote_args(
        "claude",
        "Carry out the approved plan in .cellix/plans/001.md",
    );
    let sent = std::fs::read_to_string(machines.remote_project().join(".cellix/plans/001.md"));
    assert_eq!(
        sent.unwrap(),
        "# Tidy the readme\n",
        "the last one approved"
    );
    // The agent there is in a host of its own, which a Cellix there lists.
    let listed = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("ls")
        .env("HOME", machines.remote.path())
        .env("XDG_CACHE_HOME", machines.remote.path().join(".cache"))
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed.contains("proj") && listed.contains("Claude Code"),
        "{listed}"
    );

    // A branch the other machine hasn't got.
    git(&root, &["checkout", "-q", "-b", "feature"]);
    let out = machines.cellix(&["plan", "send", "box"]).output().unwrap();
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        why.contains("On box: ~/proj has no branch feature here. Push it there, then send again."),
        "{why}"
    );
    // One that's there but not checked out.
    git(&machines.remote_project(), &["branch", "feature"]);
    let out = machines.cellix(&["plan", "send", "box"]).output().unwrap();
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(
        why.contains("~/proj is on branch main here, not feature. Switch it (git switch feature)"),
        "{why}"
    );
    // A machine SSH can't reach.
    let out = machines
        .cellix(&["plan", "send", "nowhere"])
        .output()
        .unwrap();
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(
        why.contains("Couldn't reach nowhere over SSH: ssh: Could not resolve hostname nowhere"),
        "{why}"
    );
    // A project folder the other machine hasn't got.
    git(&root, &["checkout", "-q", "main"]);
    std::fs::rename(
        machines.remote_project(),
        machines.remote.path().join("elsewhere"),
    )
    .unwrap();
    let out = machines.cellix(&["plan", "send", "box"]).output().unwrap();
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(
        why.contains("On box: There's no folder ~/proj here."),
        "{why}"
    );
    assert_eq!(
        machines.remote_args("claude").lines().count(),
        1,
        "nothing more started there"
    );
}
