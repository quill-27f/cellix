//! An agent moved keeps its conversation: from a terminal's Cellix to Desktop's and back, past
//! its host going as at a restart, and from one machine to another. The agents are stand-ins
//! that keep their conversations where the real ones do and say what they were started with;
//! the other machine is `handoff::Machines`'s.

use super::handoff::{Machines, quit_stopping};
use super::{Screen, WAIT, cell_of, wait_written};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn executable(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A stand-in Claude Code: says what it was started with, and keeps its conversation as Claude
/// Code does, without Cellix's hooks: its process's file in `~/.claude/sessions`, and the
/// transcript in the project's folder under `~/.claude/projects`, which names the folder it
/// runs in. Resumed, it holds the conversation it was given.
fn claude_script(place: &str) -> String {
    format!(
        "#!/bin/sh\necho \"$*\" >> \"$HOME/claude-args\"\nid=conv-claude\n\
         case \"$*\" in *--resume*) id=$(echo \"$*\" | sed 's/.*--resume \\([^ ]*\\).*/\\1/') ;; esac\n\
         mkdir -p \"$HOME/.claude/sessions\"\n\
         printf '{{\"pid\":%s,\"sessionId\":\"%s\",\"cwd\":\"%s\"}}' $$ \"$id\" \"$PWD\" > \"$HOME/.claude/sessions/$$.json\"\n\
         pf=$(printf '%s' \"$PWD\" | sed 's/[^A-Za-z0-9]/-/g')\n\
         mkdir -p \"$HOME/.claude/projects/$pf\"\n\
         t=\"$HOME/.claude/projects/$pf/$id.jsonl\"\n\
         [ -f \"$t\" ] || printf '{{\"cwd\":\"%s\",\"said\":\"first words\"}}\\n' \"$PWD\" > \"$t\"\n\
         echo \"stand-in claude on {place} holding $id\"\n\
         while IFS= read -r line; do echo \"got: $line\"; done\n"
    )
}

/// A stand-in Gemini CLI that tells Cellix its session as Gemini CLI's hooks do, through the
/// real hook run by a shell of its own, as an agent runs a hook's command, and says what it was
/// started with.
fn gemini_script(hooks: bool) -> String {
    let cellix = env!("CARGO_BIN_EXE_cellix");
    let hook = if hooks {
        format!(
            "printf '{{\"session_id\":\"conv-gem\",\"transcript_path\":\"%s/.gemini/tmp/x/chats/conv-gem.json\",\
             \"cwd\":\"%s\",\"hook_event_name\":\"SessionStart\"}}' \"$HOME\" \"$PWD\" | \
             sh -c \"'{cellix}' hook --agent Gemini session-start >/dev/null 2>&1; true\"\n"
        )
    } else {
        String::new()
    };
    format!(
        "#!/bin/sh\necho \"$*\" >> \"$HOME/gemini-args\"\n{hook}echo \"stand-in gemini $*\"\n\
         while IFS= read -r line; do echo \"got: $line\"; done\n"
    )
}

fn press(screen: &mut Screen, text: &str) {
    let (x, y) =
        cell_of(screen, text).unwrap_or_else(|| panic!("no {text}:\n{}", screen.contents()));
    let x = x + 1;
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
}

/// Where `text` first stands from the top: a tab's name, where the bar at the foot may say it
/// too.
fn top_cell_of(screen: &Screen, text: &str) -> Option<(u16, u16)> {
    let contents = screen.contents();
    contents.lines().enumerate().find_map(|(row, line)| {
        let at = line.find(text)?;
        Some((line[..at].chars().count() as u16 + 1, row as u16 + 1))
    })
}

fn right_press(screen: &mut Screen, text: &str) {
    let (x, y) =
        top_cell_of(screen, text).unwrap_or_else(|| panic!("no {text}:\n{}", screen.contents()));
    let x = x + 1;
    screen.send(format!("\x1b[<2;{x};{y}M\x1b[<2;{x};{y}m").as_bytes());
}

/// Runs a palette command.
fn palette(screen: &mut Screen, words: &str) {
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(words.as_bytes());
    screen.wait_for(words);
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
}

/// Waits for a file beside a host's socket in `cache` that ends with `ending`.
fn wait_beside(cache: &Path, ending: &str) -> PathBuf {
    let deadline = Instant::now() + WAIT;
    loop {
        let base = cache.join("cellix/sessions");
        for folder in std::fs::read_dir(&base).into_iter().flatten().flatten() {
            for file in std::fs::read_dir(folder.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                if file.path().to_string_lossy().ends_with(ending) {
                    return file.path();
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "no {ending} in {}",
            cache.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn kill_hosts(cache: &Path) {
    let hosts = format!("session-host {}", cache.display());
    let _ = std::process::Command::new("pkill")
        .args(["-9", "-f", &hosts])
        .status();
    std::thread::sleep(Duration::from_millis(300));
}

/// Waits for the stand-in `name` to have been started `times` times: what a resumed one shows
/// is on screen already, in what its card kept of the last one.
fn wait_args(home: &Path, name: &str, times: usize) {
    let deadline = Instant::now() + WAIT;
    while args_of(home, name).lines().count() < times {
        assert!(
            Instant::now() < deadline,
            "{name} started {:?}",
            args_of(home, name)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn args_of(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join(format!("{name}-args"))).unwrap_or_default()
}

/// Claude Code with no Cellix hooks, started in a terminal's Cellix and stopped there by Stop
/// and Quit, comes back in Desktop on its own conversation; its host then lost as at a
/// restart, the terminal's Cellix opened again resumes it too. Cellix learns the conversation
/// from Claude Code's own file of its process, where before it only showed it.
#[test]
fn claude_codes_conversation_is_kept_from_terminal_to_desktop_and_back() {
    let machines = Machines::new();
    let root = machines.project();
    executable(&machines.bin.path().join("claude"), &claude_script("here"));
    let home = machines.local.path().to_path_buf();
    let path = machines.path();
    let cache = tempfile::Builder::new()
        .prefix("cxm")
        .tempdir_in("/tmp")
        .unwrap();
    let env = [
        ("HOME", home.as_path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("TMUX", Path::new("")),
    ];
    let mut terminal = Screen::start_with(&root, &["hello.txt"], &env);
    terminal.wait_for("hello from a file");
    palette(&mut terminal, "Open Claude Code");
    terminal.wait_for("stand-in claude on here holding conv-claude");
    // What Claude Code said of its process is kept beside its host, as hooks would leave it.
    let word = wait_beside(cache.path(), ".agent");
    assert!(
        std::fs::read_to_string(&word)
            .unwrap()
            .contains("conv-claude")
    );
    // The terminal's Cellix stops it by quitting, and Desktop, opening the folder, resumes it.
    quit_stopping(&mut terminal);
    let mut desktop = Screen::start_with(&root, &["--desktop", "light", "."], &env);
    wait_written(&mut desktop, b"777;cellix;1;ready;");
    desktop.wait_for("Stopped when you quit");
    press(&mut desktop, "Resume");
    wait_args(&home, "claude", 2);
    let said = args_of(&home, "claude");
    assert!(
        said.lines()
            .last()
            .unwrap()
            .contains("--resume conv-claude"),
        "{said}"
    );
    // Desktop has its word too, beside the new host; the host goes, as when the machine
    // restarts, and the terminal's Cellix resumes it.
    wait_beside(cache.path(), ".agent");
    kill_hosts(cache.path());
    desktop.close();
    let _ = desktop.wait_end();
    let mut terminal = Screen::start_with(&root, &["hello.txt"], &env);
    terminal.wait_for("The conversation is saved");
    press(&mut terminal, "Resume");
    wait_args(&home, "claude", 3);
    let said = args_of(&home, "claude");
    assert_eq!(said.lines().count(), 3, "{said}");
    assert!(
        said.lines()
            .last()
            .unwrap()
            .contains("--resume conv-claude"),
        "{said}"
    );
    quit_stopping(&mut terminal);
    kill_hosts(cache.path());
}

/// Gemini CLI, whose hooks say its session, comes back after its host goes on that session
/// (`gemini --resume <id>`); one whose hooks never said starts again, and its card says plainly
/// why its conversation can't be resumed, rather than starting it blank unannounced.
#[test]
fn gemini_resumes_where_its_hooks_said_and_says_why_where_they_didnt() {
    let machines = Machines::new();
    let root = machines.project();
    let gemini = machines.bin.path().join("gemini");
    executable(&gemini, &gemini_script(true));
    let home = machines.local.path().to_path_buf();
    let path = machines.path();
    let cache = tempfile::Builder::new()
        .prefix("cxg")
        .tempdir_in("/tmp")
        .unwrap();
    let env = [
        ("HOME", home.as_path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("TMUX", Path::new("")),
    ];
    let mut screen = Screen::start_with(&root, &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    palette(&mut screen, "Open Gemini CLI");
    screen.wait_for("stand-in gemini");
    wait_beside(cache.path(), ".agent");
    kill_hosts(cache.path());
    screen.close();
    let _ = screen.wait_end();
    let mut screen = Screen::start_with(&root, &["hello.txt"], &env);
    screen.wait_for("The conversation is saved");
    press(&mut screen, "Resume");
    screen.wait_for("stand-in gemini --resume conv-gem");
    quit_stopping(&mut screen);
    kill_hosts(cache.path());

    // Without its hooks, nothing says which conversation it held.
    executable(&gemini, &gemini_script(false));
    std::fs::remove_dir_all(cache.path().join("cellix")).unwrap();
    let mut screen = Screen::start_with(&root, &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    palette(&mut screen, "Open Gemini CLI");
    screen.wait_for("stand-in gemini");
    kill_hosts(cache.path());
    screen.close();
    let _ = screen.wait_end();
    let mut screen = Screen::start_with(&root, &["hello.txt"], &env);
    screen.wait_for("Cellix never learned");
    screen.wait_for("Start Again");
    quit_stopping(&mut screen);
}

/// Move to Machine takes Claude Code to another machine on its conversation: it stops here,
/// its transcript goes to where Claude Code keeps it there, naming the project's folder there,
/// and it starts there resumed, shown here in a tab named with the machine. Move to This Machine brings it
/// back the same way, stopping it there.
#[test]
fn an_agent_moves_to_another_machine_and_back_with_its_conversation() {
    let machines = Machines::new();
    let root = machines.project();
    executable(&machines.bin.path().join("claude"), &claude_script("here"));
    let remote_bin = machines.remote.path().join("bin");
    executable(&remote_bin.join("claude"), &claude_script("box"));
    let home = machines.local.path().to_path_buf();
    let path = machines.path();
    let cache = tempfile::Builder::new()
        .prefix("cxv")
        .tempdir_in("/tmp")
        .unwrap();
    let env = [
        ("HOME", home.as_path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("TMUX", Path::new("")),
    ];
    let mut screen = Screen::start_with(&root, &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    palette(&mut screen, "Open Claude Code");
    screen.wait_for("stand-in claude on here holding conv-claude");
    wait_beside(cache.path(), ".agent");
    right_press(&mut screen, "Claude Code");
    screen.wait_for("Move to Machine");
    press(&mut screen, "Move to Machine");
    screen.wait_for("box");
    press(&mut screen, "box");
    screen.wait_for("stand-in claude on box holding conv-claude");
    screen.wait_for("box · Cl");
    let said = machines.remote_args("claude");
    assert!(said.contains("--resume conv-claude"), "{said}");
    // The transcript went where Claude Code keeps it there, naming the folder there.
    let there = dunce::canonicalize(machines.remote_project()).unwrap();
    let folder: String = there
        .display()
        .to_string()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let carried = machines
        .remote
        .path()
        .join(".claude/projects")
        .join(folder)
        .join("conv-claude.jsonl");
    let text = std::fs::read_to_string(&carried).unwrap();
    assert!(text.contains("first words"), "{text}");
    assert!(
        text.contains(&format!("\"cwd\":\"{}\"", there.display())),
        "{text}"
    );
    // Nothing of it is kept here to resume: it moved.
    assert!(
        !screen.contents().contains("Stopped"),
        "{}",
        screen.contents()
    );
    screen.send(b"over there\r");
    screen.wait_for("got: over there");

    // And back.
    right_press(&mut screen, "box · Cl");
    screen.wait_for("Move to This Machine");
    press(&mut screen, "Move to This Machine");
    wait_args(&home, "claude", 2);
    screen.wait_for("stand-in claude on here holding conv-claude");
    let said = args_of(&home, "claude");
    assert!(
        said.lines()
            .last()
            .unwrap()
            .contains("--resume conv-claude"),
        "{said}"
    );
    screen.wait_gone("box · Cl");
    quit_stopping(&mut screen);
    kill_hosts(cache.path());
}
