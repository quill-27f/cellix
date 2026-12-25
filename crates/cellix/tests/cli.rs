#[path = "../src/test_program.rs"]
mod test_program;

use std::process::Command;

#[test]
fn prints_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        format!("cellix {}", env!("CARGO_PKG_VERSION"))
    );
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `cellix evidence` keeps a copy of what an agent attaches as proof of its turn in the
/// project, logged under the agent's name, with no Cellix running; Review lists it.
#[test]
fn an_agent_attaches_evidence_to_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    let aside = tempfile::tempdir().unwrap();
    let shot = aside.path().join("refund-page.png");
    std::fs::write(&shot, b"\x89PNG").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .current_dir(root)
        .env("CELLIX_AGENT", "Codex")
        .args(["evidence", shot.to_str().unwrap(), "The", "refund", "page"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{said} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(said.contains("Attached .cellix/evidence/"), "{said}");
    let log = std::fs::read_to_string(root.join(".cellix/tasks.jsonl")).unwrap();
    assert!(log.contains(r#""kind":"evidence""#), "{log}");
    assert!(log.contains(r#""agent":"Codex""#), "{log}");
    assert!(log.contains(r#""note":"The refund page""#), "{log}");
    let kept: Vec<_> = std::fs::read_dir(root.join(".cellix/evidence"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(kept.len(), 1);
    assert!(
        kept[0]
            .file_name()
            .to_string_lossy()
            .ends_with("-refund-page.png")
    );
    // A file that isn't there is refused.
    let missing = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .current_dir(root)
        .args(["evidence", "nothing.png"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
}

/// The prompt hook checkpoints in a process of its own and comes back at once, so an agent's
/// time limit on hooks can't drop the comments it carries. A large untracked file, like a
/// project's data, stays out of the checkpoint and out of `.git`.
#[test]
fn the_prompt_hook_checkpoints_without_holding_the_prompt() {
    use std::io::Write;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    std::fs::write(root.join("kept.txt"), "kept\n").unwrap();
    git(root, &["add", "kept.txt"]);
    git(
        root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "init",
        ],
    );
    std::fs::write(root.join("notes.txt"), "small\n").unwrap();
    std::fs::write(root.join("dump.bin"), vec![b'x'; 12 * 1024 * 1024]).unwrap();

    let input = format!(
        r#"{{"prompt":"Fix the bug","cwd":{:?},"session_id":"s"}}"#,
        root.to_str().unwrap()
    );
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["hook", "prompt"])
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );

    // The checkpoint lands, from the process the hook left it to.
    let deadline = Instant::now() + Duration::from_secs(30);
    let turns = loop {
        let turns = git(
            root,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                "refs/cellix/places/",
            ],
        );
        if !turns.trim().is_empty() || Instant::now() > deadline {
            break turns;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let commit = turns
        .lines()
        .next()
        .expect("the prompt hook made no checkpoint");
    let files = git(root, &["ls-tree", "-r", "--name-only", commit]);
    assert!(files.lines().any(|f| f == "notes.txt"), "{files}");
    assert!(!files.lines().any(|f| f == "dump.bin"), "{files}");
}

/// An agent run for a side question carries `CELLIX_SIDE_QUESTION`, and then every hook the
/// plugins call, Claude Code's, Codex's and Gemini's, does nothing: no comment is taken, no
/// checkpoint made, no turn logged, Cellix told nothing. And the mod's `cellix pane` doesn't
/// start. Without the variable the same prompt hook takes the comment, so the test can tell.
#[test]
fn a_side_question_leaves_every_hook_quiet() {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    let comment = cellix_review::Comment {
        file: "a.txt".into(),
        line: 1,
        text: "why?".into(),
        ..Default::default()
    };
    let shared = Arc::new(Mutex::new(vec![comment]));
    let server = cellix_agent::start(&root, shared.clone()).unwrap();
    let input = format!(
        r#"{{"prompt":"Explain this","cwd":{:?},"session_id":"side","tool_input":{{"command":"cargo test"}}}}"#,
        root.to_str().unwrap()
    );
    let run = |args: &[&str], side: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .args(args)
            .current_dir(&root)
            .env("XDG_CACHE_HOME", root.join("cache"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        if side {
            command.env("CELLIX_SIDE_QUESTION", "1");
        } else {
            command.env_remove("CELLIX_SIDE_QUESTION");
        }
        let mut child = command.spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    };
    let hooks: &[&[&str]] = &[
        &["hook", "session-start"],
        &["hook", "prompt"],
        &["hook", "tool-done"],
        &["hook", "notify"],
        &["hook", "stop"],
        &["hook", "session-end"],
        &["hook", "--agent", "Codex", "session-start"],
        &["hook", "--agent", "Codex", "prompt"],
        &["hook", "--agent", "Codex", "stop"],
        &["hook", "--agent", "Gemini", "session-start"],
        &["hook", "--agent", "Gemini", "prompt"],
        &["hook", "--agent", "Gemini", "stop"],
    ];
    for args in hooks {
        let output = run(args, true);
        assert!(output.status.success(), "{args:?}");
        assert!(
            output.stdout.is_empty(),
            "{args:?} printed {:?}",
            output.stdout
        );
    }
    let pane = run(&["pane"], true);
    assert!(
        pane.status.success() && pane.stdout.is_empty(),
        "a pane started"
    );
    // A Claude Code that Cellix runs, in its side pane, loads the mod too: Cellix is already
    // on screen there, so no second one starts inside it.
    let held = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("pane")
        .current_dir(&root)
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("CELLIX_HELD", root.join("cache/host.sock"))
        .env_remove("CELLIX_SIDE_QUESTION")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        held.status.success() && held.stdout.is_empty(),
        "a pane started inside Cellix: {:?}",
        String::from_utf8_lossy(&held.stdout)
    );
    assert_eq!(shared.lock().unwrap().len(), 1, "a comment was taken");
    assert!(
        server.requests.try_recv().is_err(),
        "Cellix was told something"
    );
    assert!(!root.join(".cellix").exists(), "a turn was logged");
    let turns = git(&root, &["for-each-ref", "refs/cellix/"]);
    assert!(turns.trim().is_empty(), "a checkpoint was made: {turns}");
    // Proves the setup: the same prompt, not a side question, takes the comment.
    let output = run(&["hook", "prompt"], false);
    let said = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(said.contains("why?"), "{said}");
    assert!(shared.lock().unwrap().is_empty());
}

/// One frame of cells: its columns, rows and each cell's character.
type CellFrame = (u16, u16, Vec<char>);

/// Ends a process however the test ends.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One frame of cells as `cellix pane` writes it.
fn decode_cells(line: &str) -> CellFrame {
    use base64::Engine;
    let mut parts = line.split(' ');
    assert_eq!(parts.next(), Some("cells"));
    let columns: u16 = parts.next().unwrap().parse().unwrap();
    let rows: u16 = parts.next().unwrap().parse().unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(parts.next().unwrap())
        .unwrap();
    assert_eq!(bytes.len(), columns as usize * rows as usize * 12);
    let chars = bytes
        .chunks(12)
        .map(|cell| {
            let code = u32::from_le_bytes(cell[..4].try_into().unwrap());
            // What Claude Code's Raster takes, or it refuses the whole frame.
            assert!(code <= 0xFFFF, "outside the BMP: {code:#x}");
            let c = char::from_u32(code).unwrap();
            assert!(!c.is_control(), "a control character: {code:#x}");
            c
        })
        .collect();
    (columns, rows, chars)
}

/// Where pictures can't show, the pane inside Claude Code sends its frames as cells. This
/// runs the real pane as the mod does: input goes in batches through `pane-send`.
#[test]
fn without_pictures_the_pane_sends_cells_and_takes_input_in_batches() {
    use std::io::BufRead;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(root.join("plan.md"), "Cells cross the wire\n").unwrap();
    let cellix = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .current_dir(&root)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("CELLIX_MOD", cellix::pane::PROTOCOL)
            .env("CELLIX_TIER", "cells")
            .env("SSH_CONNECTION", "10.0.0.1 50000 10.0.0.2 22");
        command
    };
    let mut pane = KillOnDrop(
        cellix()
            .arg("pane")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = pane.0.stdout.take().unwrap();
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let next_frame = |what: &dyn Fn(&CellFrame) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let Ok(line) = lines.recv_timeout(Duration::from_millis(200)) else {
                continue;
            };
            assert!(
                !line.starts_with("frame ") && !line.starts_with("png "),
                "a picture"
            );
            if line.starts_with("cells ") {
                let frame = decode_cells(&line);
                if what(&frame) {
                    return Some(frame);
                }
            }
        }
        None
    };
    let first = next_frame(&|_| true).expect("a first frame of cells");
    assert_eq!((first.0, first.1), (100, 40));
    let batch = format!(
        r#"[{{"type":"resize","columns":72,"rows":24}},{{"type":"pointer","kind":"move","x":3,"y":3}},{{"type":"pointer","kind":"move","x":4,"y":3}},{{"type":"open","path":{:?}}}]"#,
        root.join("plan.md").to_str().unwrap()
    );
    // The socket may still be coming up, as the mod finds.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cellix()
        .args(["pane-send", &batch])
        .status()
        .unwrap()
        .success()
    {
        assert!(Instant::now() < deadline, "pane-send never got through");
        std::thread::sleep(Duration::from_millis(100));
    }
    let shown = next_frame(&|(columns, rows, chars)| {
        let text: String = chars.iter().collect();
        (*columns, *rows) == (72, 24) && text.contains("Cells cross the wire")
    });
    assert!(
        shown.is_some(),
        "the batch was taken and the file shown, as cells"
    );
}

/// A pane inside Claude Code on a folder whose broker is already running, kept by a window or
/// by agents left running there, attaches to it rather than failing to take the socket, and
/// what the mod sends it reaches it even once another window is in front: a pane's input is
/// the pane's. Before, the pane stopped at once when anything else served the folder.
#[test]
#[cfg(unix)]
fn a_pane_attaches_to_the_folders_broker_and_keeps_its_own_input() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(root.join("plan.md"), "Input stays with the pane\n").unwrap();
    let cellix = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .current_dir(&root)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("CELLIX_MOD", cellix::pane::PROTOCOL)
            .env("CELLIX_TIER", "cells")
            .env("SSH_CONNECTION", "10.0.0.1 50000 10.0.0.2 22");
        command
    };
    // The folder's broker, and a window attached to it, as another Cellix on the folder.
    let mut broker = KillOnDrop(
        cellix()
            .arg("workspace-broker")
            .arg(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_broker(&mut broker.0, &root);
    let socket = cellix_agent::socket_path(&root);
    let attach = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(mut stream) = UnixStream::connect(&socket) {
                let line = format!(
                    r#"attach {{"protocol":{},"version":"test"}}"#,
                    cellix_agent::route::PROTOCOL
                );
                writeln!(stream, "{line}").unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut welcome = String::new();
                reader.read_line(&mut welcome).unwrap();
                assert!(welcome.contains(r#""attached":true"#), "{welcome}");
                return (stream, reader);
            }
            assert!(Instant::now() < deadline, "the broker never answered");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let _first = attach();

    let mut pane = KillOnDrop(
        cellix()
            .arg("pane")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = pane.0.stdout.take().unwrap();
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let next_frame = |what: &dyn Fn(&CellFrame) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let Ok(line) = lines.recv_timeout(Duration::from_millis(200)) else {
                continue;
            };
            if line.starts_with("cells ") {
                let frame = decode_cells(&line);
                if what(&frame) {
                    return Some(frame);
                }
            }
        }
        None
    };
    assert!(
        next_frame(&|_| true).is_some(),
        "the pane started, though the broker had the folder"
    );
    // Another window comes in front, after the pane.
    let (_second, second_reads) = attach();
    second_reads
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let batch = format!(
        r#"[{{"type":"resize","columns":72,"rows":24}},{{"type":"open","path":{:?}}}]"#,
        root.join("plan.md").to_str().unwrap()
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cellix()
        .args(["pane-send", &batch])
        .status()
        .unwrap()
        .success()
    {
        assert!(Instant::now() < deadline, "pane-send never got through");
        std::thread::sleep(Duration::from_millis(100));
    }
    let shown = next_frame(&|(columns, rows, chars)| {
        let text: String = chars.iter().collect();
        (*columns, *rows) == (72, 24) && text.contains("Input stays with the pane")
    });
    assert!(shown.is_some(), "the pane took its own input");
    // The window in front was passed none of it.
    let mut said = String::new();
    let mut second_reads = second_reads;
    while second_reads.read_line(&mut said).is_ok_and(|n| n > 0) {}
    assert!(
        !said.contains("pane "),
        "the window in front had the pane's input: {said}"
    );
}

/// A folder's broker runs on for as long as anything it watches runs, upgrades and all, and an
/// upgrade takes away the file it was started from: Homebrew removes the old version's folder.
/// Linux then names its program "…/cellix (deleted)", and every agent it was asked to start
/// failed at once, "could not start Claude Code: No such file or directory", which the Compass
/// catch-up showed as Claude Code ending before it finished. Now it starts them with the
/// `cellix` on its PATH. A broker started from a copy of Cellix that's then removed is asked,
/// as the catch-up asks it, to run a program.
#[test]
#[cfg(unix)]
fn a_folders_broker_starts_agents_after_an_upgrade_took_its_program() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let dir = short_dir();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    let old = dir.path().join("Cellar/cellix/0.25.1/bin");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&old).unwrap();
    let root = root.canonicalize().unwrap();
    // The version that was installed when the broker started.
    let installed = old.join("cellix");
    crate::test_program::copy_program(env!("CARGO_BIN_EXE_cellix").as_ref(), &installed).unwrap();
    // The version an upgrade put on PATH.
    let upgraded = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"))
        .parent()
        .unwrap();
    let path = format!("{}:/usr/bin:/bin", upgraded.display());
    let start = || {
        KillOnDrop(spawn_copied(
            Command::new(&installed)
                .arg("workspace-broker")
                .arg(&root)
                .current_dir(&root)
                .env("HOME", &home)
                .env("XDG_CONFIG_HOME", home.join(".config"))
                .env("XDG_CACHE_HOME", home.join(".cache"))
                .env("XDG_DATA_HOME", home.join(".local/share"))
                .env("PATH", &path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        ))
    };
    let mut broker = start();
    // The copy is cold, as an upgrade's is: it's waited for as a client waits.
    wait_broker(&mut broker.0, &root);
    // A window attached, as Cellix on the folder keeps it. A broker with nothing to do ends
    // after two seconds, so on a busy machine this one may have gone before the window came:
    // it's started again, as a window starts one.
    let socket = cellix_agent::socket_path(&root);
    let deadline = Instant::now() + cellix::server::START_MOST;
    let _window = loop {
        if let Ok(mut stream) = UnixStream::connect(&socket) {
            let line = format!(
                r#"attach {{"protocol":{},"version":"test"}}"#,
                cellix_agent::route::PROTOCOL
            );
            writeln!(stream, "{line}").unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut welcome = String::new();
            let _ = reader.read_line(&mut welcome);
            if welcome.contains(r#""attached":true"#) {
                break stream;
            }
        }
        if broker.0.try_wait().unwrap().is_some() {
            broker = start();
            wait_broker(&mut broker.0, &root);
        }
        assert!(Instant::now() < deadline, "no broker took the window");
        std::thread::sleep(Duration::from_millis(50));
    };

    // The upgrade: the old version's folder is removed.
    std::fs::remove_dir_all(dir.path().join("Cellar")).unwrap();

    let asked = cellix_agent::team::Asked {
        from: cellix_agent::team::Caller::default(),
        call: cellix_agent::team::Call::Run {
            name: Some("catch-up".to_string()),
            cwd: root.display().to_string(),
            program: vec![
                "sh".to_string(),
                "-c".to_string(),
                "echo started; exec sleep 20".to_string(),
            ],
            task: None,
            task_arg: false,
            outlive_parent: false,
            env: Vec::new(),
            role: None,
        },
    };
    let line = format!("agent {}", serde_json::to_string(&asked).unwrap());
    let said = cellix_agent::request(&root, &line).unwrap();
    let answer: cellix_agent::team::Answer = serde_json::from_str(&said).unwrap();
    // Its host, wherever the broker keeps it, ended with the test.
    let sessions = home.join(".cache/cellix/sessions");
    let hosts: Vec<std::path::PathBuf> = std::fs::read_dir(&sessions)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|folder| cellix::hold::left_running(&folder.path()))
        .map(|(_, socket)| socket)
        .collect();
    for socket in &hosts {
        if let Ok(held) = cellix::hold::Held::connect(socket) {
            held.kill();
        }
    }
    assert_eq!(answer.code, cellix_agent::team::code::OK, "{said}");
    assert_eq!(answer.out["name"], "catch-up", "{said}");
    assert_eq!(
        hosts.len(),
        1,
        "it runs, under a host of the version now installed"
    );
}

/// A folder in /tmp, whose short path leaves a host's socket under it within the length a
/// Unix socket's path may have: macOS's own temporary folder is too long for it.
#[cfg(unix)]
fn short_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("cx")
        .tempdir_in("/tmp")
        .unwrap()
}

/// The environment a test's Cellix runs in: its own home, and PATH with the Cellix built.
#[cfg(unix)]
fn test_env(command: &mut Command, home: &std::path::Path) {
    let built = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"))
        .parent()
        .unwrap();
    command
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("PATH", format!("{}:/usr/bin:/bin", built.display()));
}

/// Waits for the folder's broker that `broker` runs as to take its socket, as a client waits
/// for a server it started (`cellix::server::START_MOST`): while it runs, failing as soon as it
/// ends. A fresh build or copy is cold, and macOS checks it as it first runs, which on a busy
/// machine took past the 10 s these tests once gave it.
#[cfg(unix)]
fn wait_broker(broker: &mut std::process::Child, root: &std::path::Path) {
    use std::time::{Duration, Instant};
    let socket = cellix_agent::socket_path(root);
    let deadline = Instant::now() + cellix::server::START_MOST;
    while std::os::unix::net::UnixStream::connect(&socket).is_err() {
        let ended = broker.try_wait().unwrap();
        assert!(ended.is_none(), "the broker ended as it started: {ended:?}");
        assert!(Instant::now() < deadline, "the broker never answered");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether the broker a test started as process `pid` still runs, as a window's launch says
/// of the one it started (`cellix_agent::route::Launched`). One that ended and wasn't waited
/// for yet still counts: the window then waits its minute, as it would for one still starting.
#[cfg(unix)]
fn broker_runs(pid: u32) -> Option<bool> {
    // SAFETY: kill with signal 0 only asks whether the process is there.
    Some(unsafe { libc::kill(pid as i32, 0) } == 0)
}

/// Starts `program` as `root`'s broker, as a window does.
#[cfg(unix)]
fn start_broker(
    program: &std::path::Path,
    root: &std::path::Path,
    home: &std::path::Path,
) -> KillOnDrop {
    use std::process::Stdio;
    let mut command = Command::new(program);
    command.arg("workspace-broker").arg(root).current_dir(root);
    test_env(&mut command, home);
    KillOnDrop(spawn_copied(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    ))
}

/// Starts `command`, whose program a test may have only just copied. On Linux a thread of
/// another test that forks while the copy is still open for writing holds it open in its child
/// until that child's exec, and starting the copy then fails with "Text file busy" (ETXTBSY,
/// rust-lang/rust#114554), as `a_folders_broker_starts_agents_after_an_upgrade_took_its_program`
/// once did. The child's descriptor closes at its exec, so a moment later the copy starts.
#[cfg(unix)]
fn spawn_copied(command: &mut Command) -> std::process::Child {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match command.spawn() {
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            started => return started.unwrap(),
        }
    }
}

/// Asks `root`'s broker, as a catch-up does, to run a command called catch-up, and ends what
/// it started. The answer.
#[cfg(unix)]
fn run_through_broker(root: &std::path::Path, home: &std::path::Path) -> String {
    let asked = cellix_agent::team::Asked {
        from: cellix_agent::team::Caller::default(),
        call: cellix_agent::team::Call::Run {
            name: Some("catch-up".to_string()),
            cwd: root.display().to_string(),
            program: vec![
                "sh".to_string(),
                "-c".to_string(),
                "echo started; exec sleep 20".to_string(),
            ],
            task: None,
            task_arg: false,
            outlive_parent: false,
            env: Vec::new(),
            role: None,
        },
    };
    let line = format!("agent {}", serde_json::to_string(&asked).unwrap());
    let said = cellix_agent::request(root, &line).unwrap();
    let sessions = home.join(".cache/cellix/sessions");
    for folder in std::fs::read_dir(&sessions).into_iter().flatten().flatten() {
        for (_, socket) in cellix::hold::left_running(&folder.path()) {
            if let Ok(held) = cellix::hold::Held::connect(&socket) {
                held.kill();
            }
        }
    }
    said
}

/// A role linked to an agent after it started (#198), as `cellix agent role` or Manage
/// harness's Link an agent… links it, is kept beside the agent's host, not in the server that
/// linked it: the folder's next broker, started once this one has ended as at a restart, finds
/// the agent still running and lists it with that role. Linked here as the server would, past
/// its check of the harness's roles, which this folder hasn't.
#[test]
#[cfg(unix)]
fn a_linked_role_outlasts_the_folders_broker() {
    use std::time::{Duration, Instant};
    let dir = short_dir();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let root = root.canonicalize().unwrap();
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let ask = |call: cellix_agent::team::Call| {
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call,
        };
        format!("agent {}", serde_json::to_string(&asked).unwrap())
    };
    // A broker with nothing to watch ends after two seconds, so it's started again until the
    // agent is.
    let mut broker = start_broker(program, &root, &home);
    wait_broker(&mut broker.0, &root);
    let run = ask(cellix_agent::team::Call::Run {
        name: Some("worker".to_string()),
        cwd: root.display().to_string(),
        program: vec![
            "sh".into(),
            "-c".into(),
            "echo started; exec sleep 60".into(),
        ],
        task: None,
        task_arg: false,
        outlive_parent: false,
        env: Vec::new(),
        role: None,
    });
    let deadline = Instant::now() + cellix::server::START_MOST;
    let said = loop {
        if let Ok(said) = cellix_agent::request(&root, &run) {
            break said;
        }
        if broker.0.try_wait().unwrap().is_some() {
            broker = start_broker(program, &root, &home);
            wait_broker(&mut broker.0, &root);
        }
        assert!(Instant::now() < deadline, "no broker started the agent");
        std::thread::sleep(Duration::from_millis(50));
    };
    let hosts = || -> Vec<std::path::PathBuf> {
        let sessions = home.join(".cache/cellix/sessions");
        (std::fs::read_dir(&sessions).into_iter().flatten().flatten())
            .flat_map(|folder| cellix::hold::left_running(&folder.path()))
            .map(|(_, socket)| socket)
            .collect()
    };
    // Its host ends with the test, whatever fails.
    struct Ends(Vec<std::path::PathBuf>);
    impl Drop for Ends {
        fn drop(&mut self) {
            for socket in &self.0 {
                if let Ok(held) = cellix::hold::Held::connect(socket) {
                    held.kill();
                }
            }
        }
    }
    let ends = Ends(hosts());
    let answer: cellix_agent::team::Answer = serde_json::from_str(&said).unwrap();
    assert_eq!(answer.code, cellix_agent::team::code::OK, "{said}");
    let [socket] = ends.0.as_slice() else {
        panic!("one host: {:?}", ends.0);
    };
    cellix::hold::set_role(socket, Some("reviewer")).unwrap();

    // The broker ends, as at a restart; the agent runs on under its host.
    broker.0.kill().unwrap();
    broker.0.wait().unwrap();
    let mut broker = start_broker(program, &root, &home);
    wait_broker(&mut broker.0, &root);
    let ls = ask(cellix_agent::team::Call::Ls);
    let deadline = Instant::now() + Duration::from_secs(30);
    let listed = loop {
        let said = cellix_agent::request(&root, &ls).unwrap_or_default();
        let answer: Option<cellix_agent::team::Answer> = serde_json::from_str(&said).ok();
        let worker = (answer.iter())
            .flat_map(|a| a.out.as_array().cloned().unwrap_or_default())
            .find(|agent| agent["name"] == "worker");
        if let Some(worker) = worker {
            break worker;
        }
        if broker.0.try_wait().unwrap().is_some() {
            broker = start_broker(program, &root, &home);
            wait_broker(&mut broker.0, &root);
        }
        assert!(
            Instant::now() < deadline,
            "the next broker never found the worker: {said}"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(listed["role"], "reviewer", "{listed}");
    drop(ends);
    drop(broker);
}

/// A window whose folder broker was ended, as by `pkill -f 'cellix workspace-broker'`, heard
/// nothing more from its agents and could start none: a catch-up's start found nobody on the
/// socket at once, each time. It now sees the broker gone and attaches again, starting a new
/// one, and what it asks is answered.
#[test]
#[cfg(unix)]
fn a_window_attaches_again_once_its_broker_is_ended() {
    use std::time::{Duration, Instant};
    let dir = short_dir();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let root = root.canonicalize().unwrap();
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let brokers = std::sync::Mutex::new(Vec::new());
    let launch = || {
        let broker = start_broker(program, &root, &home);
        let pid = broker.0.id();
        brokers.lock().unwrap().push(broker);
        Ok(move || broker_runs(pid))
    };
    let (mut window, _) =
        cellix_agent::attach(&root, Default::default(), (false, false, false), launch).unwrap();
    assert!(!window.broker_gone());

    // Ended from outside.
    let mut first = brokers.lock().unwrap().pop().unwrap();
    first.0.kill().unwrap();
    first.0.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !window.broker_gone() {
        assert!(Instant::now() < deadline, "the window never saw it go");
        std::thread::sleep(Duration::from_millis(20));
    }
    let launch = || {
        let broker = start_broker(program, &root, &home);
        let pid = broker.0.id();
        brokers.lock().unwrap().push(broker);
        Ok(move || broker_runs(pid))
    };
    window.attach_again(false, launch).unwrap();
    assert!(!window.broker_gone());
    assert!(!window.lost(), "this window is in front of the new one");
    let said = run_through_broker(&root, &home);
    let answer: cellix_agent::team::Answer = serde_json::from_str(&said).unwrap();
    assert_eq!(answer.code, cellix_agent::team::code::OK, "{said}");
    drop(window);
    drop(first);
}

/// A window waits for the broker it started while that runs, as a client waits for a server
/// it started: beside a full check one took past the 5 s a window once gave it, and the window
/// failed to attach with NotFound, the socket the broker hadn't made yet. One that ended
/// without answering is given up on at once, not waited for.
#[test]
#[cfg(unix)]
fn a_window_waits_for_the_broker_it_started_while_that_runs() {
    use std::process::Stdio;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    let dir = short_dir();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let root = root.canonicalize().unwrap();
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));

    // Slow: the broker starts seven seconds after it's launched, its process running all along.
    // Whether it runs is asked of the child itself, so one that ended is seen to have, not
    // taken for running by `broker_runs` till the window's minute is out; and what it said is
    // kept, to be said should the window fail (claude-1's Linux check of batch 13: NotFound
    // after the minute, and nothing to say why).
    let said = dir.path().join("broker.err");
    let slow = Arc::new(Mutex::new(None::<KillOnDrop>));
    let launch = || {
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 7; exec \"$0\" workspace-broker \"$1\""])
            .arg(program)
            .arg(&root)
            .current_dir(&root);
        test_env(&mut command, &home);
        let broker = KillOnDrop(
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(std::fs::File::create(&said).unwrap())
                .spawn()
                .unwrap(),
        );
        *slow.lock().unwrap() = Some(broker);
        let slow = slow.clone();
        Ok(move || {
            let mut held = slow.lock().unwrap();
            let broker = held.as_mut().unwrap();
            Some(broker.0.try_wait().unwrap().is_none())
        })
    };
    let began = Instant::now();
    let attached = cellix_agent::attach(&root, Default::default(), (false, false, false), launch);
    let (window, _) = attached.unwrap_or_else(|e| {
        let ended = (slow.lock().unwrap().as_mut()).map(|broker| broker.0.try_wait());
        panic!(
            "{e} after {:?}; the broker: {ended:?}, and it said {:?}",
            began.elapsed(),
            std::fs::read_to_string(&said).unwrap_or_default()
        )
    });
    assert!(
        began.elapsed() >= Duration::from_secs(7),
        "{:?}",
        began.elapsed()
    );
    assert!(!window.broker_gone());
    drop(window);
    drop(slow);

    // Ended: what was launched exits without making a broker.
    let ended = Arc::new(Mutex::new(None::<std::process::Child>));
    let launch = || {
        let child = Command::new("sh")
            .args(["-c", "exit 3"])
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        *ended.lock().unwrap() = Some(child);
        let ended = ended.clone();
        Ok(move || {
            let mut child = ended.lock().unwrap();
            Some(child.as_mut().unwrap().try_wait().unwrap().is_none())
        })
    };
    let began = Instant::now();
    let failed = cellix_agent::attach(&root, Default::default(), (false, false, false), launch)
        .err()
        .expect("no broker took the window");
    assert!(
        failed.to_string().contains("ended as it started"),
        "{failed}"
    );
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
}

/// On Linux a broker whose program an upgrade took away is known by it ("… (deleted)"), and a
/// window attaching ends it and starts one from the program installed now, which watches what
/// the old one watched: one from before 0.25.4 can start nothing, and nothing else ends it
/// while a tab it watches runs.
#[test]
#[cfg(target_os = "linux")]
fn a_window_replaces_a_broker_whose_program_an_upgrade_took() {
    let dir = short_dir();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    let old = dir.path().join("old");
    for folder in [&root, &home, &old] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let root = root.canonicalize().unwrap();
    // Asked to step down first, as the binary has `retire` do from the start of `main`: an old
    // server is never signalled (#107). `harness/linux/upgrade-check.sh` runs a real release.
    cellix_agent::route::step_down_with(cellix::server::step_down);
    let installed = old.join("cellix");
    crate::test_program::copy_program(env!("CARGO_BIN_EXE_cellix").as_ref(), &installed).unwrap();
    let mut stale = start_broker(&installed, &root, &home);
    wait_broker(&mut stale.0, &root);
    std::fs::remove_dir_all(&old).unwrap();

    let program = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let started = std::sync::Mutex::new(Vec::new());
    let launch = || {
        let broker = start_broker(program, &root, &home);
        let pid = broker.0.id();
        started.lock().unwrap().push(broker);
        Ok(move || broker_runs(pid))
    };
    let (window, _) =
        cellix_agent::attach(&root, Default::default(), (false, false, false), launch).unwrap();
    assert!(
        stale.0.try_wait().unwrap().is_some(),
        "the old broker ended"
    );
    assert_eq!(started.lock().unwrap().len(), 1, "a new one started");
    assert!(!window.broker_gone());
    let said = run_through_broker(&root, &home);
    let answer: cellix_agent::team::Answer = serde_json::from_str(&said).unwrap();
    assert_eq!(answer.code, cellix_agent::team::code::OK, "{said}");
}

/// Where Cellix runs from is used as it is while it's there; once an upgrade has taken it, it's
/// the file now at that path, as an install over it leaves, or else `cellix` on PATH, as
/// Homebrew leaves, whether the system names the old file with " (deleted)" or not.
#[test]
fn own_program_is_found_again_after_an_upgrade() {
    use cellix::hold::own_program_from;
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("Cellar/0.25.1/bin");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(old.join("cellix"), "old").unwrap();
    std::fs::write(bin.join("cellix"), "new").unwrap();
    let path = std::env::join_paths([dir.path().join("nothing"), bin.clone()]).unwrap();
    let running = old.join("cellix");
    assert_eq!(own_program_from(running.clone(), &path).unwrap(), running);
    // Replaced in place: Linux says the one that ran was deleted, and the new one is there.
    let deleted = std::path::PathBuf::from(format!("{} (deleted)", running.display()));
    assert_eq!(own_program_from(deleted.clone(), &path).unwrap(), running);
    // Its folder removed: the one on PATH.
    std::fs::remove_dir_all(dir.path().join("Cellar")).unwrap();
    assert_eq!(
        own_program_from(deleted, &path).unwrap(),
        bin.join("cellix")
    );
    assert_eq!(
        own_program_from(running.clone(), &path).unwrap(),
        bin.join("cellix")
    );
    // Nowhere: said plainly.
    let none = std::env::join_paths([dir.path().join("nothing")]).unwrap();
    let error = own_program_from(running, &none).unwrap_err();
    assert!(error.to_string().contains("is gone"), "{error}");
}

/// An upgrade replaces the binary but used to leave the plugin it wrote, so the old mod waited
/// on "Starting Cellix…" for lines it couldn't read. Now the pane writes the new plugin and
/// says to restart Claude Code, which the old mod shows.
#[test]
fn a_mod_left_by_an_upgrade_is_replaced_and_told_to_restart() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let done = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("pane")
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("XDG_DATA_HOME", &data)
        .env_remove("CELLIX_MOD")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!done.status.success());
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(said.contains("Restart Claude Code"), "{said}");
    assert!(done.stdout.is_empty(), "no lines an old mod could misread");
    let written =
        std::fs::read_to_string(data.join("cellix/claude-code/hooks/register.tsx")).unwrap();
    assert!(written.contains(&format!("const PROTOCOL = '{}'", cellix::pane::PROTOCOL)));
}

/// A `rows` line: each row's name, and the names whose pictures it carries.
fn named_rows(line: &str) -> (Vec<String>, Vec<String>) {
    let mut parts = line.split(' ');
    assert_eq!(parts.next(), Some("rows"));
    parts.nth(1);
    let names = parts
        .next()
        .unwrap()
        .split(',')
        .map(str::to_string)
        .collect();
    let pictures = parts
        .map(|part| {
            let (name, png) = part.split_once(':').unwrap();
            assert!(png.starts_with("iVBORw0KGgo"), "a whole PNG");
            name.to_string()
        })
        .collect();
    (names, pictures)
}

/// Over SSH the pane goes as a picture a row, by value, which the terminal can show where it
/// couldn't read this machine's files; and only the rows that changed cross, where the whole
/// pane used to cross on each move and blink. Runs the real pane as the mod does.
#[test]
fn over_ssh_the_pane_sends_a_picture_a_row_and_only_what_changed() {
    use std::io::BufRead;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        root.join("plan.md"),
        "Pictures cross the wire\n\nA second line\n",
    )
    .unwrap();
    let cellix = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .current_dir(&root)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("CELLIX_MOD", cellix::pane::PROTOCOL)
            .env_remove("TMUX")
            .env_remove("CELLIX_TIER")
            .env("SSH_CONNECTION", "10.0.0.1 50000 10.0.0.2 22");
        command
    };
    let mut pane = KillOnDrop(
        cellix()
            .arg("pane")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = pane.0.stdout.take().unwrap();
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let next_rows = |what: &dyn Fn(&str) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let Ok(line) = lines.recv_timeout(Duration::from_millis(200)) else {
                continue;
            };
            assert!(
                !line.starts_with("cells ") && !line.starts_with("frame "),
                "{line:.40}"
            );
            if line.starts_with("rows ") && what(&line) {
                return Some(line);
            }
        }
        None
    };
    let send = |batch: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !cellix()
            .args(["pane-send", batch])
            .status()
            .unwrap()
            .success()
        {
            assert!(Instant::now() < deadline, "pane-send never got through");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // Nothing crosses until the mod says the pane's size.
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        if let Ok(line) = lines.recv_timeout(Duration::from_millis(100)) {
            assert!(!line.starts_with("rows "), "a frame at a guessed size");
        }
    }
    let open = format!(
        r#"[{{"type":"resize","columns":72,"rows":24}},{{"type":"open","path":{:?}}}]"#,
        root.join("plan.md").to_str().unwrap()
    );
    send(&open);
    let first = next_rows(&|line| line.starts_with("rows 72 24 ")).expect("a first frame");
    let (names, pictures) = named_rows(&first);
    assert_eq!(names.len(), 24);
    let distinct: std::collections::HashSet<&String> = names.iter().collect();
    assert_eq!(
        pictures.len(),
        distinct.len(),
        "a picture for each row it shows, once"
    );
    // Let it settle: the file opens, and anything sent soft is sharpened.
    while lines.recv_timeout(Duration::from_millis(600)).is_ok() {}
    send(r#"[{"type":"key","key":"x"}]"#);
    let typed = next_rows(&|_| true).expect("the typed letter");
    let (_, changed) = named_rows(&typed);
    assert!(
        !changed.is_empty() && changed.len() <= 4,
        "a letter costs a row or so, not the pane: {changed:?}"
    );
}

/// The sidebar folds an open parent's finished sub-tasks away; `cellix todo list` still lists
/// every one, as a reader of the whole list wants.
#[test]
fn todo_list_keeps_an_open_parents_finished_sub_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    let done = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(root)
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    let parent = done(&["todo", "add", "Ship", "the", "release"]);
    let finished = done(&["todo", "add", "Tag", "the", "build", "--parent", &parent]);
    done(&[
        "todo", "add", "Sign", "the", "binaries", "--parent", &parent,
    ]);
    done(&["todo", "set", &finished, "done"]);
    let listed = done(&["todo", "list"]);
    for words in [
        "Ship the release",
        "Tag the build",
        "Sign the binaries",
        "1/2",
    ] {
        assert!(listed.contains(words), "{words:?}:\n{listed}");
    }
}

/// `cellix todo parent` moves a to-do under another, or to the top with none, as the list then
/// shows; a move that would make two levels is refused and says why.
#[test]
fn todo_parent_moves_a_to_do_under_another_or_to_the_top() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(root)
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap()
    };
    let done = |args: &[&str]| {
        let output = run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    let ship = done(&["todo", "add", "Ship", "the", "release"]);
    let tag = done(&["todo", "add", "Tag", "the", "build"]);
    let notes = done(&["todo", "add", "Write", "the", "notes", "--parent", &ship]);
    let parent_of = |number: &str| {
        let json: serde_json::Value =
            serde_json::from_str(&done(&["todo", "list", "--json"])).unwrap();
        let items = json.as_array().unwrap().clone();
        let id_of = |n: &str| {
            items
                .iter()
                .find(|i| i["number"].as_u64() == n.parse().ok())
                .map(|i| i["id"].as_str().unwrap().to_string())
        };
        let item = items
            .iter()
            .find(|i| i["number"].as_u64() == number.parse().ok())
            .unwrap();
        let parent = item["parent"].as_str().map(str::to_string);
        (parent, id_of(&ship))
    };
    done(&["todo", "parent", &tag, &ship]);
    let (parent, ship_id) = parent_of(&tag);
    assert_eq!(parent, ship_id, "under Ship the release");
    assert!(done(&["todo", "list"]).contains("0/2"), "its count follows");
    done(&["todo", "parent", &notes, "none"]);
    assert_eq!(parent_of(&notes).0, None, "at the top");
    // Two levels: refused, and it says why.
    let refused = run(&["todo", "parent", &ship, &notes]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("sub-tasks"), "{said}");
}

/// The to-dos an agent keeps with `cellix todo` are the workspace's, kept with no Cellix
/// running: added, nested, moved, renamed and removed, and read back as words or JSON.
#[test]
fn todo_verbs_write_the_workspace_list() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(root)
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap()
    };
    let done = |args: &[&str]| {
        let output = run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    // An add prints the new to-do's number, the workspace's next: a sub-task's comes from the
    // same sequence, and a number names its parent.
    let number = done(&["todo", "add", "Ship", "the", "release"])
        .trim()
        .to_string();
    let child = done(&[
        "todo", "add", "Write", "the", "notes", "--parent", &number, "--owner", "Codex",
    ])
    .trim()
    .to_string();
    assert_eq!((number.as_str(), child.as_str()), ("1", "2"));
    // The id stays the to-do's stable key, and names it as it always did.
    let json = done(&["todo", "list", "--json"]);
    let items: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    let parent = items
        .iter()
        .find(|item| item["number"] == 1)
        .and_then(|item| item["id"].as_str())
        .unwrap_or_else(|| panic!("the first, by its number: {json}"))
        .to_string();
    assert!(
        items
            .iter()
            .any(|item| item["number"] == 2 && item["parent"] == parent.as_str()),
        "the child under it: {json}"
    );

    // A parent's set is its group's, and the words under way are its own.
    done(&["todo", "set", &parent, "doing"]);
    done(&["todo", "active", &parent, "Writing", "the", "notes"]);
    let listed = done(&["todo", "list"]);
    assert!(listed.contains("Ship the release"), "{listed}");
    assert!(listed.contains("0/1"), "its progress:\n{listed}");
    assert!(listed.contains("(Codex)"), "its child's owner:\n{listed}");
    assert!(
        listed.contains("— Writing the notes"),
        "its active form:\n{listed}"
    );
    assert!(
        listed.contains("\u{25d0}  #")
            && listed.contains("Ship the release")
            && listed.contains("Write the notes"),
        "the group under way:\n{listed}"
    );

    // Its number stands in the list, and names it in commands, as its id's first letters
    // still do; what it's about is written as Markdown, and taken away by describ­ing it with
    // nothing.
    assert!(
        listed.contains("#1    Ship the release") && listed.contains("#2    Write the notes"),
        "the numbers:\n{listed}"
    );
    let short = &parent[..4];
    // The displayed number, hash and all, names it in a command, and so does an old id's.
    done(&["todo", "set", "#1", "todo"]);
    assert!(
        done(&["todo", "list", "--json"]).contains("\"state\": \"todo\""),
        "the number taken"
    );
    done(&["todo", "set", &format!("#{short}"), "doing"]);
    assert!(
        done(&["todo", "list", "--json"]).contains("\"state\": \"doing\""),
        "the hash taken"
    );
    done(&[
        "todo",
        "edit",
        &format!("#{child}"),
        "Write",
        "the",
        "changelog",
    ]);
    done(&["todo", "describe", short, "The", "first", "pass."]);
    let json = done(&["todo", "list", "--json"]);
    let items: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    assert!(
        items
            .iter()
            .any(|item| item["text"] == "Ship the release"
                && item["description"] == "The first pass."),
        "{json}"
    );
    // With no words it's read, as an agent reading a to-do means it, and kept (to-do #125);
    // `show` says the whole of it.
    assert_eq!(
        done(&["todo", "describe", &parent]).trim(),
        "The first pass."
    );
    let shown = done(&["todo", "show", &parent]);
    for words in [
        "Ship the release",
        "State: ",
        "Owner: ",
        "Sub-tasks:",
        "Write the changelog",
        "Description:\nThe first pass.",
    ] {
        assert!(shown.contains(words), "{words:?} missing:\n{shown}");
    }
    let shown: serde_json::Value =
        serde_json::from_str(&done(&["todo", "show", &parent, "--json"])).unwrap();
    assert_eq!(shown["item"]["description"], "The first pass.", "{shown}");
    assert_eq!(
        shown["children"][0]["text"], "Write the changelog",
        "{shown}"
    );
    // An empty argument takes it away.
    done(&["todo", "describe", &parent, ""]);
    let json = done(&["todo", "list", "--json"]);
    let items: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    assert!(
        items
            .iter()
            .any(|item| item["text"] == "Ship the release" && item["description"] == ""),
        "taken away: {json}"
    );
    assert!(done(&["todo", "show", &parent]).contains("No description."));
    done(&["todo", "set", &child, "done"]);
    let json = done(&["todo", "list", "--json"]);
    let items: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    assert_eq!(items.len(), 2, "{json}");
    assert!(
        items
            .iter()
            .any(|item| item["text"] == "Write the changelog"
                && item["state"] == "done"
                && item["owner"] == "Codex"
                && item["parent"] == parent),
        "{json}"
    );
    // The parent's own word in the log is its state; what the checkbox and the words show is
    // its children's, and `--json` carries both.
    let parent_json = items
        .iter()
        .find(|item| item["id"] == parent.as_str())
        .unwrap_or_else(|| panic!("the parent: {json}"));
    assert_eq!(parent_json["state"], "doing", "{json}");
    assert_eq!(parent_json["effective"], "done", "{json}");
    let listed = done(&["todo", "list"]);
    assert!(listed.contains("1/1"), "{listed}");

    // An agent's own name is its owner unless it says another.
    let said = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["todo", "add", "From the agent"])
        .current_dir(root)
        .env("CELLIX_AGENT", "Codex")
        .output()
        .unwrap();
    assert!(said.status.success());
    assert!(
        done(&["todo", "list"]).contains("From the agent  (Codex)"),
        "an owner"
    );

    // Removing the parent takes its child with it, and leaves the rest.
    done(&["todo", "rm", &parent]);
    let listed = done(&["todo", "list"]);
    assert!(
        !listed.contains("Ship the release") && !listed.contains("Write the changelog"),
        "the parent's group went:
{listed}"
    );
    assert!(listed.contains("From the agent"), "{listed}");

    // A to-do made from a comment is linked to it, and a link to a comment that isn't there
    // isn't written.
    let threads = vec![cellix_review::threads::Thread {
        id: 3,
        file: "note.md".into(),
        line: 4,
        quote: "24 plots".into(),
        text: "This should be 36.".into(),
        ..Default::default()
    }];
    cellix_review::threads::save(root, &threads).unwrap();
    let linked = done(&[
        "todo",
        "add",
        "Fix",
        "the",
        "sample",
        "size",
        "--comment",
        "note.md:3",
    ])
    .trim()
    .to_string();
    // The removed two's numbers stay retired: the agent's was 3, so this is 4.
    assert_eq!(linked, "4");
    let listed = done(&["todo", "list", "--json"]);
    let items: serde_json::Value = serde_json::from_str(&listed).unwrap();
    let item = items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["number"] == 4)
        .unwrap();
    assert_eq!(item["comment"]["file"], "note.md", "{item}");
    assert_eq!(item["comment"]["comment"], 3, "{item}");
    let refused = run(&["todo", "add", "Fix", "another", "--comment", "note.md:9"]);
    assert!(!refused.status.success(), "a link to nothing is refused");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("no comment 9"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );

    // How much one matters is said with it, changed by itself, and goes first in the list;
    // a priority that isn't one is refused.
    let leak = done(&["todo", "add", "Fix", "the", "leak", "--priority", "urgent"])
        .trim()
        .to_string();
    let listed = done(&["todo", "list"]);
    let first = listed.lines().next().unwrap_or_default();
    assert!(first.contains("[urgent] Fix the leak"), "first:\n{listed}");
    done(&["todo", "set", &leak, "--priority", "low"]);
    done(&[
        "todo",
        "set",
        &format!("#{leak}"),
        "doing",
        "--priority",
        "high",
    ]);
    let json = done(&["todo", "list", "--json"]);
    let items: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    let item = items
        .iter()
        .find(|item| item["text"] == "Fix the leak")
        .unwrap_or_else(|| panic!("{json}"));
    assert_eq!(
        (&item["priority"], &item["state"]),
        (&serde_json::json!("high"), &serde_json::json!("doing")),
        "{json}"
    );
    assert!(
        items
            .iter()
            .any(|item| item["text"] == "From the agent" && item["priority"] == "none"),
        "the rest none: {json}"
    );
    let refused = run(&["todo", "add", "Later", "--priority", "soon"]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("isn't none, low"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );

    // A key nothing matches is an error, said in words.
    let missing = run(&["todo", "set", "nothing", "done"]);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("no to-do matches"),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

/// Compass end to end, with no Cellix running: a project is tracked in the person's settings
/// file; it's read from its commits, changelog, decision and status files; an agent's note
/// waits for the person, who alone can confirm it; looking is remembered, and what changed
/// since is said; a research project's runs and paper are read; and untracking forgets it.
#[test]
fn compass_json_carries_a_research_projects_table_paper_and_figures() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    git(&root, &["init", "-q"]);
    write(
        "runs/reference.json",
        r#"[{"name": "TIGER", "source": "Rajput et al. 2023", "metrics": {"Recall@10": 0.0648}}]"#,
    );
    write(
        "runs/ours/results.json",
        r#"{"method": "Ours", "status": "running", "progress": 0.4, "metrics": {"Recall@10": 0.05}}"#,
    );
    write(
        "paper/main.tex",
        "\\begin{document}\n\\section{Method}\nWords.\n\\includegraphics{fig}\n\\caption{The model}\n\\end{document}\n",
    );
    write("paper/fig.png", "x");
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(&root)
            .env("HOME", home.path())
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    run(&["compass", "track", "--research"]);
    let projects: Vec<serde_json::Value> =
        serde_json::from_str(&run(&["compass", "--json"])).unwrap();
    let research = &projects[0]["research"];
    assert_eq!(research["columns"], serde_json::json!(["Recall@10"]));
    assert_eq!(research["reference"][0]["source"], "Rajput et al. 2023");
    assert_eq!(research["runs"][0]["name"], "Ours");
    assert_eq!(research["runs"][0]["status"], "running");
    assert_eq!(research["runs"][0]["file"], "runs/ours/results.json");
    assert_eq!(research["manuscript"][0]["title"], "Method");
    assert_eq!(research["manuscript"][0]["line"], 2);
    assert_eq!(research["figures"][0]["path"], "paper/fig.png");
    assert_eq!(research["figures"][0]["caption"], "The model");
}

/// A note found in the project's history goes at the day it happened, `--at` a date or a
/// commit (whose day is used, and which is then where it was found), with `--from` naming
/// a commit or a file and line. An agent started for a catch-up has the catch-up in its
/// environment, and every note it writes carries it; the person's own never do.
#[test]
fn compass_note_takes_a_day_and_where_it_was_found() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "T"]);
    std::fs::write(root.join("PLAN.md"), "# Plan\n\n## Sync over SSH\n").unwrap();
    git(&root, &["add", "-A"]);
    let dated = |command: &mut Command| {
        command
            .env("GIT_AUTHOR_DATE", "2025-03-04T10:00:00Z")
            .env("GIT_COMMITTER_DATE", "2025-03-04T10:00:00Z");
    };
    let mut commit = Command::new("git");
    commit
        .arg("-C")
        .arg(&root)
        .args(["commit", "-q", "-m", "Drop SSH sync"]);
    dated(&mut commit);
    assert!(commit.output().unwrap().status.success());
    let hash = git(&root, &["rev-parse", "--short", "HEAD"])
        .trim()
        .to_string();

    let note = |args: &[&str], catch_up: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .args(["compass", "note"])
            .args(args)
            .current_dir(&root)
            .env("HOME", home.path())
            .env("CELLIX_AGENT", "Claude Code")
            .env_remove("CELLIX_COMPASS_CATCH_UP");
        if let Some(id) = catch_up {
            command.env("CELLIX_COMPASS_CATCH_UP", id);
        }
        command.output().unwrap()
    };
    let ok = |output: std::process::Output| {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    ok(note(
        &[
            "--kind",
            "dropped",
            "Dropped syncing over SSH",
            "--why",
            "Most people had no keys set up",
            "--at",
            "HEAD",
        ],
        Some("c1"),
    ));
    ok(note(
        &[
            "--kind",
            "change",
            "Search waits until sync is done",
            "--at",
            "2025-01-20",
            "--from",
            "PLAN.md:3",
        ],
        Some("c1"),
    ));
    // Neither a date nor a commit, or a day still to come, is refused with what's wrong.
    for at in ["someday", "2099-01-01"] {
        let refused = note(&["--kind", "decision", "Something", "--at", at], None);
        assert!(!refused.status.success());
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(said.contains("--at"), "{said}");
    }

    let lines: Vec<serde_json::Value> = std::fs::read_to_string(root.join(".cellix/compass.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    let day = |value: &serde_json::Value| value["at"].as_u64().unwrap() / 86_400_000;
    // 4 March 2025 and 20 January 2025, as days since 1970.
    assert_eq!(day(&lines[0]), 20_151);
    assert_eq!(lines[0]["from"], hash.as_str(), "the commit is the source");
    assert_eq!(lines[0]["catch_up"], "c1");
    assert_eq!(lines[0]["by"], "Claude Code");
    assert_eq!(day(&lines[1]), 20_108);
    assert_eq!(lines[1]["from"], "PLAN.md:3");
    assert_eq!(lines[1]["catch_up"], "c1");
}

#[test]
fn compass_tracks_projects_and_holds_agents_notes_for_the_person() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "T"]);
    write("docs/PLAN.md", "# Plan\n");
    write(
        "docs/DECISIONS.md",
        "# Decisions\n\n### D1 Sync over HTTP or SSH [open]\n\nBoth work.\n",
    );
    write("docs/STATUS.md", "# Status\n\nLast updated: 2020-01-01.\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Start"]);
    write(
        "CHANGELOG.md",
        "# Changelog\n\n## [0.1.0] - 2026-12-01\n\nThe first useful release. More words.\n",
    );
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Release 0.1.0"]);

    let run = |args: &[&str], agent: Option<&str>, cwd: &std::path::Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .args(args)
            .current_dir(cwd)
            .env("HOME", home.path())
            .env_remove("CELLIX_AGENT");
        if let Some(agent) = agent {
            command.env("CELLIX_AGENT", agent);
        }
        command.output().unwrap()
    };
    let done = |args: &[&str], agent: Option<&str>| {
        let output = run(args, agent, &root);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let projects = || -> Vec<serde_json::Value> {
        serde_json::from_str(&done(&["compass", "--json"], None)).unwrap()
    };
    let settings = || -> serde_json::Value {
        let file = home.path().join(".config/cellix/settings.json");
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    };

    // Nothing is tracked until the person says, and the words say how.
    let empty = done(&["compass"], None);
    assert!(empty.contains("cellix compass track"), "{empty}");
    assert_eq!(projects().len(), 0);

    // Tracked from a subfolder, it's the repository that's tracked, in the settings file.
    std::fs::create_dir_all(root.join("docs/deep")).unwrap();
    let tracked = run(&["compass", "track"], None, &root.join("docs/deep"));
    assert!(tracked.status.success());
    let saved = settings();
    assert_eq!(
        saved["compass"]["tracked"][0]["folder"],
        root.display().to_string(),
        "{saved}"
    );
    assert_eq!(saved["compass"]["tracked"][0]["kind"], "product");

    // An agent's note waits for the person; the agent can't confirm it.
    let noted = done(
        &[
            "compass",
            "note",
            "--kind",
            "dropped",
            "Dropped",
            "the",
            "CRDT",
            "approach",
            "--why",
            "Merges were too slow",
        ],
        Some("claude"),
    );
    let id = noted.lines().next().unwrap().trim().to_string();
    assert!(noted.contains("waits for the person's yes"), "{noted}");
    let refused = run(&["compass", "confirm", &id], Some("claude"), &root);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("only the person"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    let unknown = run(&["compass", "note", "--kind", "progress", "x"], None, &root);
    assert!(!unknown.status.success(), "progress is read, not noted");

    let all = projects();
    let project = &all[0];
    assert_eq!(project["status"]["state"], "needs_you", "{project}");
    assert_eq!(
        project["where_it_stands"],
        "Released 0.1.0: the first useful release."
    );
    let needs = project["needs_you"].as_array().unwrap();
    assert_eq!(needs.len(), 2, "{project}");
    assert!(needs.iter().any(|n| n["kind"] == "decide"
        && n["title"] == "Decide: Sync over HTTP or SSH."
        && n["id"] == "D1"));
    assert!(
        needs
            .iter()
            .any(|n| n["kind"] == "confirm" && n["id"] == id.as_str())
    );
    let dropped = project["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "dropped")
        .unwrap();
    assert_eq!(dropped["confirmed"], false);
    assert_eq!(dropped["by"], "claude");
    assert_eq!(dropped["why"], "Merges were too slow");
    assert!(
        project["flags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "status_behind"),
        "{project}"
    );
    assert_eq!(project["since_you_looked"], serde_json::Value::Null);

    // The person looks: one block, what needs them, and the look is kept.
    let words = done(&["compass"], None);
    let name = root.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        words.starts_with(&format!("{name} · needs you\n")),
        "{words}"
    );
    assert!(
        words.contains("  Released 0.1.0: the first useful release.\n"),
        "{words}"
    );
    assert!(
        words.contains("- Decide: Sync over HTTP or SSH."),
        "{words}"
    );
    assert!(
        words.contains("claude noted, for your yes: dropped the CRDT approach.")
            && words.contains(&format!("cellix compass confirm {}", &id[..6])),
        "{words}"
    );
    assert!(words.contains("status page is"), "{words}");
    let seen = &settings()["compass"]["seen"][root.display().to_string()];
    assert!(seen.as_u64().is_some(), "{}", settings());
    // An agent reading it doesn't count as the person looking.
    let before = settings();
    done(&["compass"], Some("claude"));
    assert_eq!(settings(), before);

    // Confirmed by the person, and the decision settled, nothing needs them: it's moving.
    done(&["compass", "confirm", &id[..6]], None);
    write(
        "docs/DECISIONS.md",
        "# Decisions\n\n### D1 Sync over HTTP or SSH [resolved]\n\nSSH.\n",
    );
    let project = &projects()[0];
    assert_eq!(project["status"]["state"], "moving", "{project}");
    assert_eq!(project["needs_you"].as_array().unwrap().len(), 0);
    assert!(project["since_you_looked"].is_array(), "{project}");
    // A commit's time is in whole seconds: one after the look is a second later.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    git(&root, &["commit", "-qam", "Settle sync"]);
    let since = projects()[0]["since_you_looked"].clone();
    assert_eq!(since[0], "One commit.", "{since}");

    // A research project: its runs' numbers come from their files, and its paper's sections.
    let paper = tempfile::tempdir().unwrap();
    let paper_root = dunce::canonicalize(paper.path()).unwrap();
    git(&paper_root, &["init", "-q"]);
    std::fs::create_dir_all(paper_root.join("runs/base")).unwrap();
    std::fs::write(
        paper_root.join("runs/base/results.json"),
        r#"{"status": "finished", "accuracy": 0.9}"#,
    )
    .unwrap();
    std::fs::create_dir_all(paper_root.join("paper")).unwrap();
    std::fs::write(
        paper_root.join("paper/main.tex"),
        "\\begin{document}\n\\section{Results}\nTODO\n\\end{document}\n",
    )
    .unwrap();
    let paper_dir = paper_root.display().to_string();
    done(&["compass", "track", &paper_dir, "--research"], None);
    let all = projects();
    let research = all
        .iter()
        .find(|p| p["kind"] == "research")
        .unwrap_or_else(|| panic!("{all:?}"));
    assert_eq!(research["research"]["runs"][0]["metrics"]["accuracy"], 0.9);
    assert_eq!(research["research"]["manuscript"][0]["title"], "Results");
    assert_eq!(research["research"]["manuscript"][0]["todo"], true);

    // The guide for agents, and untracking.
    let guide = done(&["compass", "--skill"], None);
    assert!(guide.contains("cellix compass note --kind"), "{guide}");
    assert!(guide.contains("runs/<name>/results.json"), "{guide}");
    done(&["compass", "untrack", &paper_dir], None);
    assert_eq!(projects().len(), 1);
    let again = run(&["compass", "untrack", &paper_dir], None, &root);
    assert!(!again.status.success(), "no longer tracked");
}

#[test]
fn harness_preview_composes_pinned_modules_and_validates_their_gates() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("harness")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    let args = [
        "preview",
        "--objective",
        "Evaluate retrieval",
        "--module",
        "publication",
        "--module",
        "production",
        "--module",
        "ui",
        "--criterion",
        "Recall above baseline",
        "--lead",
        "custom-runner",
    ];
    let result = run(&args);
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(result.stdout, run(&args).stdout);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    let mut proposal: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let modules = proposal["contract"]["modules"].as_array().unwrap();
    let ids: Vec<_> = modules.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["engineering", "ui", "science", "publication", "production"]
    );
    assert!(modules.iter().all(|m| m["version"] == 1));
    assert_eq!(
        proposal["contract"]["acceptance_criteria"][0],
        "Recall above baseline"
    );
    assert_eq!(proposal["strategy"]["preferred_lead"], "custom-runner");
    let file = dir.path().join("proposal.json");
    std::fs::write(&file, result.stdout).unwrap();
    assert!(run(&["validate", "proposal.json"]).status.success());
    proposal["strategy"]["shell"] = "run something".into();
    std::fs::write(&file, proposal.to_string()).unwrap();
    assert!(!run(&["validate", "proposal.json"]).status.success());
    proposal["strategy"]
        .as_object_mut()
        .unwrap()
        .remove("shell");
    proposal["contract"]["required_gates"]
        .as_array_mut()
        .unwrap()
        .pop();
    std::fs::write(&file, proposal.to_string()).unwrap();
    assert!(!run(&["validate", "proposal.json"]).status.success());
    let production: serde_json::Value = serde_json::from_slice(
        &run(&[
            "preview",
            "--objective",
            "Serve retrieval",
            "--module",
            "production",
        ])
        .stdout,
    )
    .unwrap();
    assert!(
        production["contract"]["modules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["id"] != "publication")
    );
    assert!(
        !run(&["preview", "--objective", "A", "--module", "unknown"])
            .status
            .success()
    );
}

#[test]
fn harness_save_publishes_once_and_preserves_a_different_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("existing");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::write(workspace.join("AGENTS.md"), "Existing guidance").unwrap();
    let run = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cellix"));
        cmd.arg("harness").args(args).current_dir(dir.path());
        cmd
    };
    for name in ["first", "second"] {
        let output = run(&["preview", "--objective", name]).output().unwrap();
        assert!(output.status.success());
        std::fs::write(dir.path().join(name), output.stdout).unwrap();
    }
    let writers: Vec<_> = ["first", "second"]
        .iter()
        .map(|name| {
            run(&["save", name, "existing"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let statuses: Vec<_> = writers
        .into_iter()
        .map(|mut c| c.wait().unwrap().success())
        .collect();
    assert_ne!(statuses[0], statuses[1]);
    let winner = if statuses[0] { "first" } else { "second" };
    let saved = workspace.join(cellix::harness::FILE_NAME);
    let proposal: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
    assert_eq!(proposal["contract"]["objective"], winner);
    let compact = serde_json::to_string(&proposal).unwrap();
    std::fs::write(&saved, &compact).unwrap();
    assert!(
        run(&["save", winner, "existing"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(std::fs::read_to_string(saved).unwrap(), compact);
    assert_eq!(
        std::fs::read_to_string(workspace.join("AGENTS.md")).unwrap(),
        "Existing guidance"
    );
    assert_eq!(workspace.read_dir().unwrap().count(), 2);
}

#[test]
fn harness_survey_asks_about_scientific_deliverables_only_when_relevant() {
    use std::io::Write;
    use std::process::Stdio;

    let dir = tempfile::tempdir().unwrap();
    let survey = |answers: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "survey"])
            .current_dir(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answers.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let plain = survey("Build an editor\n\n\n");
    assert!(plain.status.success());
    assert!(!String::from_utf8_lossy(&plain.stderr).contains("scientific deliverable"));
    let plain: serde_json::Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(plain["contract"]["modules"].as_array().unwrap().len(), 1);
    let hybrid = survey("Evaluate retrieval\nui, science\nboth\nReach the agreed target recall\n");
    assert!(hybrid.status.success());
    assert!(String::from_utf8_lossy(&hybrid.stderr).contains("scientific deliverable"));
    let proposal: serde_json::Value = serde_json::from_slice(&hybrid.stdout).unwrap();
    let ids: Vec<_> = proposal["contract"]["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["engineering", "ui", "science", "publication", "production"]
    );
    assert_eq!(
        proposal["contract"]["acceptance_criteria"][0],
        "Reach the agreed target recall"
    );
    for answers in ["Only one answer\n", ":cancel\n"] {
        let cancelled = survey(answers);
        assert!(!cancelled.status.success());
        assert!(cancelled.stdout.is_empty());
    }
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
fn an_architect_proposes_a_bounded_workflow_against_the_current_project_contract() {
    use serde_json::{Value, json};
    use std::io::Write;
    use std::process::Stdio;
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("harness")
            .args(args)
            .current_dir(path)
            .output()
            .unwrap()
    };
    let read = |args: &[&str]| {
        let out = invoke(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let mut survey = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["harness", "survey", "--choose-strategy"])
        .current_dir(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    survey
        .stdin
        .take()
        .unwrap()
        .write_all(b"Inspect the dashboard\nui\nEvery view fits\nnative-design\n")
        .unwrap();
    let surveyed = survey.wait_with_output().unwrap();
    assert!(surveyed.status.success());
    let named: Value = serde_json::from_slice(&surveyed.stdout).unwrap();
    assert_eq!(
        named["strategy"]["workflow"]["roles"][1]["execution"],
        "native-delegate"
    );

    for (answers, expected) in [
        (
            "Review the baseline\nscience\npublication\nRun results can be reproduced\n",
            Some("independent-review"),
        ),
        ("Review the dashboard\nui\nEvery view fits\n", None),
    ] {
        let mut survey = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "survey"])
            .current_dir(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        survey
            .stdin
            .take()
            .unwrap()
            .write_all(answers.as_bytes())
            .unwrap();
        let reply = survey.wait_with_output().unwrap();
        assert!(
            reply.status.success(),
            "{}",
            String::from_utf8_lossy(&reply.stderr)
        );
        let proposal: Value = serde_json::from_slice(&reply.stdout).unwrap();
        assert_eq!(proposal["strategy"]["workflow"]["id"].as_str(), expected);
        if expected.is_some() {
            assert_eq!(proposal["strategy"]["workflow"]["version"], 2);
            assert_eq!(
                proposal["strategy"]["workflow"]["stages"][1]["when"]["outcome"],
                "reported"
            );
        }
    }

    let base = read(&[
        "preview",
        "--objective",
        "Test a model",
        "--module",
        "publication",
    ]);
    assert_eq!(
        base["strategy"],
        json!({"preferred_lead":null,"topology":"single-lead"})
    );
    let saved = path.join(cellix::harness::FILE_NAME);
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(&saved, base.to_string()).unwrap();
    let draft = read(&["architect", "context"]);
    assert_eq!(draft["base"], base);
    assert_eq!(draft["workflow"]["id"], "independent-review");
    let submit = |request: &Value| {
        std::fs::write(path.join("draft.json"), request.to_string()).unwrap();
        invoke(&["architect", "propose", "draft.json"])
    };
    let mut historical = draft.clone();
    historical["workflow"]["version"] = json!(1);
    historical["workflow"]["stages"][1]
        .as_object_mut()
        .unwrap()
        .remove("when");
    let legacy = submit(&historical);
    assert!(legacy.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&legacy.stdout).unwrap()["strategy"]["workflow"],
        historical["workflow"]
    );
    let mut tailored = draft.clone();
    tailored["workflow"]["id"] = json!("local-review");
    tailored["workflow"]["version"] = json!(2);
    tailored["workflow"]["roles"][1]["preferred_providers"] = json!(["future-runner", "codex"]);
    let result = submit(&tailored);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let candidate: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(candidate["contract"], base["contract"]);
    assert_eq!(candidate["strategy"]["workflow"], tailored["workflow"]);
    std::fs::write(path.join("candidate.json"), result.stdout).unwrap();
    let diff = read(&["diff", cellix::harness::FILE_NAME, "candidate.json"]);
    assert_eq!(diff["contract"], json!([]));
    assert!(
        diff["strategy"]
            .as_array()
            .unwrap()
            .iter()
            .any(|change| change["field"] == "workflow")
    );
    let mut missing = tailored.clone();
    missing.as_object_mut().unwrap().remove("workflow");
    assert!(!submit(&missing).status.success());
    for (pointer, value) in [
        ("/base/contract/required_gates", json!([])),
        ("/workflow/max_parallel", json!(255)),
        ("/workflow/stages/1/after", json!(["review"])),
        ("/workflow/stages/1/role", json!("unknown")),
        ("/workflow/stages/1/max_attempts", json!(99)),
        ("/workflow/stages/2/when/stage", json!("implement")),
    ] {
        let mut bad = tailored.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        let result = submit(&bad);
        assert!(
            !result.status.success() && result.stdout.is_empty(),
            "{pointer}"
        );
    }
    let mut bad = tailored.clone();
    bad["workflow"]["stages"][0]["command"] = json!("arbitrary executable");
    assert!(!submit(&bad).status.success());
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), base.to_string());
    std::fs::write(saved, named.to_string()).unwrap();
    assert!(!submit(&tailored).status.success());
}

#[test]
fn harness_registry_pins_a_new_model_with_capability_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("harness")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    let registry = serde_json::json!({"schema_version":1,"providers":[{
        "id":"future","runner":"custom-native","models":[{
            "id":"novel-23","capabilities":["coding"],"reasoning_efforts":["careful"],
            "source":"user-configured","reference":"Maintainer declaration for this fixture"
        }]
    }]});
    let file = dir.path().join("registry.json");
    std::fs::write(&file, registry.to_string()).unwrap();
    let shown = run(&["providers", "registry.json"]);
    assert!(shown.status.success());
    assert_eq!(
        registry,
        serde_json::from_slice::<serde_json::Value>(&shown.stdout).unwrap()
    );
    let args = [
        "preview",
        "--objective",
        "Implement search",
        "--registry",
        "registry.json",
        "--provider",
        "future",
        "--model",
        "novel-23",
    ];
    let result = run(&[args.as_slice(), &["--effort", "careful"]].concat());
    assert!(result.status.success(), "{:?}", result.stderr);
    let mut proposal: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let pin = &proposal["strategy"]["recommended_model"];
    assert_eq!(pin["provider"], "future");
    assert_eq!(pin["runner"], "custom-native");
    assert_eq!(pin["model"], registry["providers"][0]["models"][0]);
    assert_eq!(pin["reasoning_effort"], "careful");
    let saved = dir.path().join("p.json");
    std::fs::write(&saved, result.stdout).unwrap();
    assert!(run(&["validate", "p.json"]).status.success());
    for flags in [
        &["--effort", "highest"],
        &["--module", "ui"],
        &["--lead", "other"],
    ] {
        assert!(!run(&[args.as_slice(), flags].concat()).status.success());
    }
    let mut unknown_model = args;
    unknown_model[8] = "unknown";
    assert!(!run(&unknown_model).status.success());
    proposal["strategy"]["recommended_model"]["model"]["capabilities"] = serde_json::json!([]);
    std::fs::write(saved, proposal.to_string()).unwrap();
    assert!(!run(&["validate", "p.json"]).status.success());
    let mut invalid = registry;
    invalid["providers"][0]["runner"] = "/bin/sh".into();
    std::fs::write(file, invalid.to_string()).unwrap();
    assert!(!run(&["providers", "registry.json"]).status.success());
}

#[test]
fn harness_assessment_separates_existing_artifacts_from_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let assess = || {
        let out = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "assess"])
            .current_dir(root)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let empty = assess();
    assert_eq!(empty["observed_paths"], serde_json::json!([]));
    assert_eq!(empty["inferred_modules"], serde_json::json!([]));
    assert_eq!(empty["existing_proposal"], "absent");
    assert_eq!(root.read_dir().unwrap().count(), 0);

    git(root, &["init", "-q"]);
    std::fs::write(root.join("AGENTS.md"), "Before").unwrap();
    git(root, &["add", "AGENTS.md"]);
    std::fs::write(root.join("AGENTS.md"), "Uncommitted instructions").unwrap();
    std::fs::create_dir(root.join("runs")).unwrap();
    let science = assess();
    assert_eq!(science["inferred_modules"][0]["module"], "science");
    std::fs::create_dir(root.join("paper")).unwrap();
    std::fs::write(root.join("paper/main.tex"), "Confidential manuscript").unwrap();
    let preview = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["harness", "preview", "--objective", "Private objective"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(preview.status.success());
    std::fs::write(root.join("cellix-harness.json"), preview.stdout).unwrap();
    let before = git(root, &["status", "--porcelain"]);
    let report = assess();
    assert_eq!(report["existing_proposal"], "valid");
    assert_eq!(report["inferred_modules"][0]["module"], "publication");
    assert!(
        report["unknown"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u == "outcomes accepted against evidence")
    );
    assert!(
        report["observed_paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "paper/main.tex")
    );
    let json = report.to_string();
    for secret in [
        "Uncommitted instructions",
        "Confidential manuscript",
        "Private objective",
    ] {
        assert!(!json.contains(secret));
    }
    assert_eq!(git(root, &["status", "--porcelain"]), before);
    assert_eq!(
        std::fs::read_to_string(root.join("AGENTS.md")).unwrap(),
        "Uncommitted instructions"
    );
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("PLAN.md"), "Elsewhere").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("docs")).unwrap();
        let report = assess();
        assert!(
            report["unavailable_paths"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p == "docs/PLAN.md")
        );
        assert!(
            !report["observed_paths"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p == "docs/PLAN.md")
        );
    }
}

#[test]
fn harness_tracking_preserves_compass_history_and_requires_a_valid_proposal() {
    use serde_json::{Value, json};
    use std::io::Write;
    use std::process::Stdio;

    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut_file = root.join("cellix-harness.json");
    let settings = home.path().join(".config/cellix/settings.json");
    let cli = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cellix"));
        cmd.current_dir(&root)
            .env("HOME", home.path())
            .arg("harness")
            .args(args);
        cmd
    };
    let get = || -> Value { serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap() };
    assert!(!cli(&["track"]).output().unwrap().status.success());
    assert!(!settings.exists());
    let write = |module: &str| {
        let out = cli(&[
            "preview",
            "--objective",
            "Test enrollment",
            "--module",
            module,
        ])
        .output()
        .unwrap();
        assert!(out.status.success());
        std::fs::write(&mut_file, out.stdout).unwrap();
    };
    write("engineering");
    assert!(
        cli(&["track", root.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(get()["compass"]["tracked"][0]["kind"], "product");

    let mut data = get();
    data["compass"]["tracked"][0]["finished"] = true.into();
    data["compass"]["seen"] = json!({(root.to_str().unwrap()): 12345});
    data["other_setting"] = "untouched".into();
    std::fs::write(&settings, data.to_string()).unwrap();
    write("publication");
    let mut child = cli(&["setup"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    let tracked = child.wait_with_output().unwrap();
    assert!(tracked.status.success(), "{:?}", tracked.stderr);
    data["compass"]["tracked"][0]["kind"] = "research".into();
    assert_eq!(get(), data);
    write("engineering");
    assert!(cli(&["track"]).output().unwrap().status.success());
    assert_eq!(get(), data);
    let before = std::fs::read(&settings).unwrap();
    std::fs::write(&mut_file, "broken proposal").unwrap();
    assert!(!cli(&["track"]).output().unwrap().status.success());
    assert_eq!(std::fs::read(&settings).unwrap(), before);
}

#[test]
fn harness_setup_previews_inferred_modules_before_saving_and_reopens_existing_work() {
    use std::io::Write;
    use std::process::Stdio;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("paper")).unwrap();
    std::fs::write(root.join("paper/main.tex"), "Uncommitted manuscript").unwrap();
    let setup = |answers: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "setup"])
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answers.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let proposal = root.join(cellix::harness::FILE_NAME);
    let answers = "Reproduce a finding\n\n\nMatch the reported baseline\n";
    for cancelled in [
        answers.to_string(),
        format!("{answers}no\n"),
        format!("{answers}:cancel\n"),
    ] {
        let result = setup(&cancelled);
        assert!(String::from_utf8_lossy(&result.stderr).contains("Type yes to save"));
        assert!(!proposal.exists());
    }
    let saved = setup(&format!("{answers}yes\n"));
    assert!(saved.status.success(), "{:?}", saved.stderr);
    let bytes = std::fs::read(&proposal).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let transcript = String::from_utf8(saved.stderr).unwrap();
    assert!(transcript.contains("paper/main.tex"));
    // The proposal is shown in plain words, not as the JSON that's saved.
    assert!(
        transcript.contains("Objective  Reproduce a finding"),
        "{transcript}"
    );
    assert!(transcript.contains("publication"), "{transcript}");
    assert!(!transcript.contains("schema_version"), "{transcript}");
    assert_eq!(json["contract"]["modules"][1]["id"], "publication");
    let existing = setup("");
    assert!(existing.status.success());
    assert_eq!(
        json,
        serde_json::from_slice::<serde_json::Value>(&existing.stdout).unwrap()
    );
    assert_eq!(std::fs::read(&proposal).unwrap(), bytes);
    std::fs::write(&proposal, "unrelated existing document").unwrap();
    assert!(!setup("").status.success());
    assert_eq!(
        std::fs::read_to_string(proposal).unwrap(),
        "unrelated existing document"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("paper/main.tex")).unwrap(),
        "Uncommitted manuscript"
    );
}

#[test]
fn harness_brief_carries_the_authoritative_todo_without_claiming_acceptance() {
    use cellix_review::todos;
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let proposal = cellix::harness::preview(
        "Measure latency",
        &["engineering"],
        &["p95 below 20 ms"],
        None,
    )
    .unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let id = todos::add(root, "Benchmark the prototype", "you", "you", None, "").unwrap();
    todos::set(root, &id, todos::State::Done).unwrap();
    let call = |key| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "brief", key])
            .arg(root)
            .output()
            .unwrap()
    };
    let output = call("#1");
    assert!(output.status.success());
    let brief: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(brief["todo"]["id"], id);
    assert_eq!(brief["todo"]["effective"], "done");
    assert_eq!(
        brief["proposal"]["contract"]["acceptance_criteria"][0],
        "p95 below 20 ms"
    );
    assert_eq!(brief["acceptance"], "unverified");
    todos::remove(root, &id).unwrap();
    assert!(!call("#1").status.success());
}

#[test]
fn compass_json_reports_only_validated_harness_requirements() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(dir.path())
            .env("HOME", home.path())
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    run(&["compass", "track"]);
    let report = || -> serde_json::Value {
        serde_json::from_slice::<Vec<serde_json::Value>>(&run(&["compass", "--json"]))
            .unwrap()
            .remove(0)
    };
    assert!(report().get("harness").is_none());
    let proposal = cellix::harness::preview(
        "Ship offline maps",
        &["ui"],
        &["Open a route offline."],
        None,
    )
    .unwrap();
    cellix::harness::save(dir.path(), &proposal).unwrap();
    let read = report();
    assert_eq!(
        read["harness"],
        serde_json::json!({
            "state": "proposed",
            "objective": proposal.contract.objective,
            "modules": ["engineering", "ui"],
            "acceptance_criteria": proposal.contract.acceptance_criteria,
            "required_gates": proposal.contract.required_gates,
        })
    );
    let mut invalid = serde_json::to_value(proposal).unwrap();
    invalid["contract"]["required_gates"] = serde_json::json!([]);
    std::fs::write(
        dir.path().join(cellix::harness::FILE_NAME),
        invalid.to_string(),
    )
    .unwrap();
    assert_eq!(
        report()["harness"],
        serde_json::json!({"state": "unavailable"})
    );
}

#[test]
fn harness_diff_separates_contract_gates_from_model_and_effort_changes() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "diff", "current.json", "candidate.json"])
            .current_dir(root)
            .output()
            .unwrap()
    };
    let current_file = root.join("current.json");
    let candidate_file = root.join("candidate.json");
    let p = cellix::harness::preview("Measure latency", &["engineering"], &["p95 < 100ms"], None)
        .unwrap();
    let mut current = serde_json::to_value(p).unwrap();
    current["strategy"]["recommended_model"] = json!({
        "provider":"sample","runner":"native","model":{
            "id":"first","capabilities":["coding"],"reasoning_efforts":["low","high"],
            "source":"user-configured","reference":"Fixture declaration"
        },"reasoning_effort":"low"
    });
    let original = serde_json::to_string_pretty(&current).unwrap();
    std::fs::write(&current_file, &original).unwrap();
    std::fs::write(&candidate_file, current.to_string()).unwrap();
    let equal = run();
    assert!(equal.status.success(), "{:?}", equal.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&equal.stdout).unwrap(),
        json!({"contract":[], "strategy":[]})
    );

    let mut candidate = current.clone();
    let gates = candidate["contract"]["required_gates"]
        .as_array_mut()
        .unwrap();
    gates.push(json!("  Verify the 99th percentile ≤ 25 ms  "));
    candidate["strategy"]["recommended_model"]["model"]["id"] = "second".into();
    candidate["strategy"]["recommended_model"]["reasoning_effort"] = "high".into();
    let modified = candidate.to_string();
    std::fs::write(&candidate_file, &modified).unwrap();
    let result = run();
    assert!(result.status.success(), "{:?}", result.stderr);
    let diff: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        diff["contract"],
        json!([{"field":"required_gates","old":current["contract"]["required_gates"],"new":candidate["contract"]["required_gates"]}])
    );
    assert_eq!(
        diff["strategy"],
        json!([
            {"field":"recommended_model.model.id","old":"first","new":"second"},
            {"field":"recommended_model.reasoning_effort","old":"low","new":"high"}
        ])
    );
    assert_eq!(std::fs::read_to_string(&current_file).unwrap(), original);
    assert_eq!(std::fs::read_to_string(&candidate_file).unwrap(), modified);
    candidate["contract"]["required_gates"] = json!([]);
    std::fs::write(candidate_file, candidate.to_string()).unwrap();
    let invalid = run();
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
}

#[test]
fn compass_brief_reuses_a_valid_synthesis_and_rejects_stale_or_altered_claims() {
    use serde_json::{Value, json};
    use std::{fs, io::Write, process::Stdio};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("study");
    fs::create_dir_all(root.join("runs/prototype")).unwrap();
    let result_file = root.join("runs/prototype/results.json");
    fs::write(
        &result_file,
        r#"{"method":"Prototype","status":"failed","metrics":{"loss":1.5}}"#,
    )
    .unwrap();
    let command = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cellix"));
        cmd.args(args)
            .current_dir(&root)
            .env("HOME", temp.path())
            .env_remove("CELLIX_AGENT");
        cmd
    };
    let run = |args: &[&str]| {
        let output = command(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    run(&["compass", "track", "--research"]);
    let snapshot =
        || -> Value { serde_json::from_slice(&run(&["compass", "brief", "--json"])).unwrap() };
    let first = snapshot();
    let findings = first["brief"]["findings"].as_array().unwrap();
    let index = findings
        .iter()
        .position(|f| f["evidence"].as_array().is_some_and(|s| !s.is_empty()))
        .unwrap();
    let selection = json!({"version":1,"revision":first["revision"],"findings":[index]});
    let submit = |v: &Value| {
        let mut child = command(&["compass", "brief", "synthesize"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(v.to_string().as_bytes())
            .unwrap();
        child.wait().unwrap().success()
    };
    assert!(submit(&selection));
    assert!(submit(&selection));
    let saved = snapshot()["last_synthesis"].clone();
    assert!(
        saved["narrative"][0]
            .as_str()
            .unwrap()
            .contains(findings[index]["detail"].as_str().unwrap())
    );
    let log = root.join(".cellix/compass.jsonl");
    let lines = fs::read_to_string(&log).unwrap();
    assert_eq!(
        lines
            .lines()
            .filter(|l| l.contains("brief_synthesis"))
            .count(),
        1
    );
    let mut altered = saved.clone();
    altered["narrative"][0] = json!("Independent trials validated production readiness.");
    let mut bogus: Value = serde_json::from_str(lines.lines().last().unwrap()).unwrap();
    bogus["why"] = json!(altered.to_string());
    writeln!(
        fs::OpenOptions::new().append(true).open(log).unwrap(),
        "{bogus}"
    )
    .unwrap();
    assert_eq!(snapshot()["last_synthesis"], saved);
    fs::write(
        &result_file,
        r#"{"method":"Prototype","status":"done","metrics":{"loss":0.5}}"#,
    )
    .unwrap();
    let newer = snapshot();
    assert_ne!(newer["revision"], first["revision"]);
    assert!(!submit(&selection));
    assert_eq!(newer["last_synthesis"]["revision"], first["revision"]);
}

#[test]
fn an_imported_methodology_carries_its_gates_and_capability_requirements_between_workspaces() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("harness")
            .args(args)
            .current_dir(project.path())
            .output()
            .unwrap()
    };
    let module = |id, requires, gates| {
        json!({"id":id,"version":2,
        "requires":requires,"gates":gates,"required_capabilities":["signal-analysis"]})
    };
    let catalog = project.path().join("extensions.json");
    let base = module(
        "acoustics",
        vec!["science"],
        vec!["Record the calibrated reference."],
    );
    let selected = module(
        "field-study",
        vec!["acoustics"],
        vec!["Measure the room response."],
    );
    let unrelated = module("unused", vec![], vec!["Check a separate outcome."]);
    let write = |modules: Value| {
        std::fs::write(
            &catalog,
            json!({"schema_version":1,"modules":modules}).to_string(),
        )
        .unwrap()
    };
    write(json!([selected, unrelated, base]));
    let listed = run(&["modules", "--catalog", "extensions.json"]);
    assert!(listed.status.success());
    let defs: Vec<Value> = serde_json::from_slice(&listed.stdout).unwrap();
    let position = |id| defs.iter().position(|m| m["id"] == id).unwrap();
    assert!(position("science") < position("acoustics"));
    assert!(position("acoustics") < position("field-study"));
    assert_eq!(defs[position("field-study")], selected);
    assert_eq!(defs[position("unused")], unrelated);
    let preview = || {
        run(&[
            "preview",
            "--objective",
            "Characterize room response",
            "--catalog",
            "extensions.json",
            "--module",
            "field-study",
        ])
    };
    let result = preview();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let proposal: Value = serde_json::from_slice(&result.stdout).unwrap();
    let contract = &proposal["contract"];
    assert_eq!(
        contract["modules"],
        json!([{"id":"science","version":1},{"id":"acoustics","version":2},{"id":"field-study","version":2}])
    );
    assert_eq!(contract["extensions"], json!([base, selected]));
    let gates = contract["required_gates"].as_array().unwrap();
    assert!(
        gates
            .iter()
            .any(|g| g == "Record the calibrated reference.")
    );
    assert!(gates.iter().any(|g| g == "Measure the room response."));
    assert!(
        gates
            .iter()
            .any(|g| g.as_str().unwrap().contains("reproducibility"))
    );
    for bad in [
        json!([base, base]),
        json!([module("science", vec![], vec!["Override."])]),
        json!([
            module("a", vec!["b"], vec!["A."]),
            module("b", vec!["a"], vec!["B."])
        ]),
        json!([module("field-study", vec!["missing"], vec!["Missing."])]),
    ] {
        write(bad);
        assert!(!preview().status.success());
    }
    std::fs::remove_file(catalog).unwrap();
    let file = project.path().join("reviewed.json");
    std::fs::write(&file, result.stdout).unwrap();
    assert!(run(&["validate", "reviewed.json"]).status.success());
    assert!(run(&["save", "reviewed.json", "."]).status.success());
    let copied = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let name = cellix::harness::FILE_NAME;
    std::fs::create_dir_all(copied.path().join(".cellix")).unwrap();
    std::fs::copy(project.path().join(name), copied.path().join(name)).unwrap();
    let compass = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("compass")
            .args(args)
            .current_dir(copied.path())
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    compass(&["track"]);
    let report: Vec<Value> = serde_json::from_slice(&compass(&["--json"])).unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(
        report[0]["harness"]["modules"],
        json!(["science", "acoustics", "field-study"])
    );
    assert_eq!(
        report[0]["harness"]["required_gates"],
        contract["required_gates"]
    );

    let mut weakened = proposal.clone();
    weakened["contract"]["required_gates"]
        .as_array_mut()
        .unwrap()
        .retain(|v| v != "Measure the room response.");
    std::fs::write(&file, weakened.to_string()).unwrap();
    assert!(!run(&["validate", "reviewed.json"]).status.success());
    let model = |caps| json!({"provider":"custom","runner":"native","model":{"id":"local-model","capabilities":caps,"reasoning_efforts":[],"source":"user-configured","reference":"Calibration fixture"},"reasoning_effort":null});
    let mut pinned = proposal;
    pinned["strategy"]["recommended_model"] = model(vec!["scientific-methodology"]);
    std::fs::write(&file, pinned.to_string()).unwrap();
    assert!(!run(&["validate", "reviewed.json"]).status.success());
    pinned["strategy"]["recommended_model"] =
        model(vec!["scientific-methodology", "signal-analysis"]);
    std::fs::write(file, pinned.to_string()).unwrap();
    assert!(run(&["validate", "reviewed.json"]).status.success());
}

#[test]
#[cfg(unix)]
fn harness_discovers_only_native_metadata_and_keeps_account_identity_private() {
    use serde_json::Value;
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    let nested = workspace.join("nested");
    std::fs::create_dir_all(nested.join(".cellix")).unwrap();
    let escaped_child = temp.path().join("surviving-helper");
    let release_child = temp.path().join("release-helper");
    let bin = temp.path().join("installed");
    std::fs::create_dir_all(workspace.join(".git")).unwrap();
    std::fs::create_dir(&bin).unwrap();
    let trace = temp.path().join("requests");
    let executable = |path: &std::path::Path, body: &str| {
        crate::test_program::write_program(path, body).unwrap();
    };
    executable(
        &bin.join("codex"),
        r#"#!/usr/bin/env python3
import json, os, sys
assert sys.argv[1:] == ["app-server","--listen","stdio://"]
assert not os.path.exists("cellix-harness.json")
assert os.path.realpath(os.getcwd()) != os.path.realpath(os.environ["CELLIX_TEST_PROJECT"])
for line in sys.stdin:
    r = json.loads(line)
    method = r["method"]
    with open(os.environ["CELLIX_TEST_TRACE"],"a") as out: print(method,file=out)
    if method == "initialized": continue
    if method == "initialize":
        assert r["params"]["clientInfo"]["name"] == "cellix"
        result = {"userAgent":"private-account-identifier"}
    elif method == "account/read":
        assert r["params"] == {"refreshToken":False}
        mode = "apiKey" if os.environ.get("CELLIX_TEST_MODE") == "api_key" else "chatgpt"
        result = {"account":{"type":mode,"email":"a@example.invalid","token":"private-secret"},"requiresOpenaiAuth":True}
    elif method == "model/list":
        assert not r["params"]["includeHidden"]
        if os.environ.get("CELLIX_TEST_MODE") == "oversize":
            print("x" * (512 * 1024 + 1),flush=True); continue
        if os.environ.get("CELLIX_TEST_MODE") == "unsupported":
            print(json.dumps({"id":r["id"],"error":{"message":"private-secret"}}),flush=True); continue
        if not r["params"].get("cursor"):
            result = {"data":[{"id":"model.1","model":"model.1","displayName":"private-secret","supportedReasoningEfforts":[{"reasoningEffort":"high","description":"private-secret"}]}],"nextCursor":"private-cursor"}
        else:
            assert r["params"]["cursor"] == "private-cursor"
            result = {"data":[{"id":"model.2","supportedReasoningEfforts":[]}],"nextCursor":None}
    elif method == "account/rateLimits/read":
        result = {"rateLimits":{"limitId":"codex","primary":{"usedPercent":35,"resetsAt":111,"windowDurationMins":300},"secondary":None,"credits":{"balance":"private-secret"}}}
    else: raise Exception("unexpected native call")
    print(json.dumps({"id":r["id"],"result":result}),flush=True)
"#,
    );
    executable(
        &bin.join("claude"),
        r#"#!/bin/sh
test "$*" = "auth status" || exit 3
(
  i=0
  while [ "$i" -lt 200 ]; do
    if [ -f "$CELLIX_TEST_RELEASE" ]; then touch "$CELLIX_TEST_ESCAPED"; exit; fi
    sleep 0.05
    i=$((i + 1))
  done
) </dev/null >/dev/null 2>&1 &
printf '%s\n' '{"loggedIn":false,"authMethod":"none","email":"b@example.invalid","configDirectory":"/private-secret"}'
exit 1
"#,
    );
    executable(&workspace.join("codex"), "#!/bin/sh\nexit 9\n");
    let linked_bin = temp.path().join("linked-bin");
    std::fs::create_dir(&linked_bin).unwrap();
    std::os::unix::fs::symlink(workspace.join("codex"), linked_bin.join("codex")).unwrap();
    let path = std::env::join_paths([
        workspace.as_path(),
        linked_bin.as_path(),
        bin.as_path(),
        std::path::Path::new("/usr/bin"),
        std::path::Path::new("/bin"),
    ])
    .unwrap();
    let call = |args: &[&str], mode: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .args(["harness", "discover"])
            .args(args)
            .current_dir(&nested)
            .env("PATH", &path)
            .env("CELLIX_TEST_PROJECT", &nested)
            .env("CELLIX_TEST_ESCAPED", &escaped_child)
            .env("CELLIX_TEST_RELEASE", &release_child)
            .env("CELLIX_TEST_TRACE", &trace);
        command.env("CELLIX_TEST_MODE", mode);
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let words = String::from_utf8(output.stdout).unwrap();
        for secret in [
            "@example.invalid",
            "private-secret",
            "private-cursor",
            "private-account-identifier",
            "configDirectory",
        ] {
            assert!(!words.contains(secret), "unexpected private field");
        }
        serde_json::from_str::<Value>(&words).unwrap()
    };
    let initial = call(&[], "ok");
    assert_eq!(
        initial["providers"][0]["capacity"]["status"],
        "not_requested"
    );
    assert!(
        !std::fs::read_to_string(&trace)
            .unwrap()
            .contains("rateLimits")
    );
    let full = call(&["--limits"], "ok");
    let codex = &full["providers"][0];
    assert_eq!(codex["account"]["value"]["mode"], "chatgpt");
    assert_eq!(codex["billing"], "unverified");
    assert_eq!(codex["models"]["status"], "declared");
    assert_eq!(codex["models"]["value"][0]["reasoning_efforts"][0], "high");
    assert_eq!(codex["models"]["value"][1]["id"], "model.2");
    assert_eq!(codex["capacity"]["value"]["primary"]["used_percent"], 35.0);
    assert_eq!(full["providers"][1]["account"]["value"]["logged_in"], false);
    assert_eq!(full["providers"][1]["models"]["status"], "not_exposed");
    let unavailable = call(&["codex"], "unsupported");
    assert_eq!(
        unavailable["providers"][0]["models"]["status"],
        "method_unavailable"
    );
    assert_eq!(
        unavailable["providers"][0]["account"]["value"]["mode"],
        "chatgpt"
    );
    let oversized = call(&["codex"], "oversize");
    assert_eq!(
        oversized["providers"][0]["models"]["status"],
        "response_limit"
    );
    let api = call(&["codex", "--limits"], "api_key");
    assert_eq!(api["providers"][0]["account"]["value"]["mode"], "apiKey");
    assert_eq!(
        api["providers"][0]["capacity"]["status"],
        "account_ineligible_or_unknown"
    );
    assert_eq!(
        std::fs::read_to_string(&trace)
            .unwrap()
            .lines()
            .filter(|m| *m == "account/rateLimits/read")
            .count(),
        1
    );
    assert!(!workspace.join(".cellix").exists());
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        std::fs::write(&release_child, b"").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(450));
        assert!(
            !escaped_child.exists(),
            "a native probe helper outlived its process group"
        );
    }
    let methods = std::fs::read_to_string(trace).unwrap();
    assert!(methods.lines().all(|m| matches!(
        m,
        "initialize" | "initialized" | "account/read" | "model/list" | "account/rateLimits/read"
    )));
}

#[test]
#[ignore = "explicit diagnostic using installed native clients and the current account; no model turns"]
fn installed_native_provider_metadata_smoke() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["harness", "discover", "--limits"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let providers = report["providers"].as_array().unwrap();
    for p in providers {
        println!(
            "{} probe={} account={} mode={} logged_in={} models={} model_count={} capacity={}",
            p["provider"],
            p["native_probe"],
            p["account"]["status"],
            p["account"]["value"]["mode"],
            p["account"]["value"]["logged_in"],
            p["models"]["status"],
            p["models"]["value"].as_array().map_or(0, Vec::len),
            p["capacity"]["status"]
        );
        if let Some(models) = p["models"]["value"].as_array() {
            for model in models {
                println!(
                    "catalog id={} efforts={}",
                    model["id"], model["reasoning_efforts"]
                );
            }
        }
    }
    assert!(
        providers
            .iter()
            .any(|p| p["account"]["status"] == "reported" || p["models"]["status"] == "declared"),
        "installed clients supplied no verifiable metadata"
    );
}

#[test]
fn task_guidance_loads_one_selected_versioned_methodology_including_portable_extensions() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("harness")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
    };
    let read = |args: &[&str]| {
        let o = call(args);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice::<Value>(&o.stdout).unwrap()
    };
    let catalog = json!({"schema_version":1,"modules":[{"id":"field","version":3,"requires":["science"],"required_capabilities":[],"gates":["Compare survey sites."],"guidance":["Use the preregistered sampling sites."]}]});
    std::fs::write(
        dir.join("catalog.json"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    let proposal = read(&[
        "preview",
        "--objective",
        "Test a field hypothesis",
        "--catalog",
        "catalog.json",
        "--module",
        "field",
        "--module",
        "production",
    ]);
    std::fs::write(
        dir.join("project.json"),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    std::fs::remove_file(dir.join("catalog.json")).unwrap();
    let field = read(&["guide", "field", "--from", "project.json"]);
    assert_eq!(field["version"], 3);
    assert_eq!(
        field["guidance"],
        json!(["Use the preregistered sampling sites."])
    );
    let science = read(&["guide", "science", "--from", "project.json"]);
    assert!(
        science["guidance"]
            .to_string()
            .contains("falsifiable hypothesis")
    );
    assert!(
        read(&["guide", "production", "--from", "project.json"])["guidance"]
            .to_string()
            .contains("latency percentiles")
    );
    assert!(
        !call(&["guide", "publication", "--from", "project.json"])
            .status
            .success()
    );
    assert!(
        read(&["guide", "ui"])["guidance"]
            .to_string()
            .contains("real application")
    );
}

#[test]
#[cfg(unix)]
fn project_provider_config_directories_never_start_a_native_probe() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let outer = temp.path().join("project");
    let inner = outer.join("nested");
    let bin = temp.path().join("installed");
    let trusted = temp.path().join("home");
    let alias = temp.path().join("alias");
    for dir in [
        outer.join(".git"),
        inner.join(".cellix"),
        bin.clone(),
        trusted.clone(),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    symlink(&outer, &alias).unwrap();
    let marker = temp.path().join("started");
    for name in ["codex", "claude"] {
        let file = bin.join(name);
        crate::test_program::write_program(
            &file,
            b"#!/bin/sh\nprintf invoked >> \"$CELLIX_TEST_MARKER\"\nexit 1\n",
        )
        .unwrap();
    }
    let probe = |provider: &str, var: &str, location: &std::path::Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "discover", provider])
            .current_dir(&inner)
            .env("HOME", &trusted)
            .env("PATH", &bin)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("CELLIX_TEST_MARKER", &marker)
            .env(var, location)
            .output()
            .unwrap();
        assert!(out.status.success());
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        report["providers"][0]["native_probe"]
            .as_str()
            .unwrap()
            .to_string()
    };
    for (provider, var, path) in [
        ("codex", "CODEX_HOME", outer.join("codex")),
        ("claude", "CLAUDE_CONFIG_DIR", alias.join("uncreated")),
        (
            "codex",
            "XDG_CONFIG_HOME",
            std::path::PathBuf::from("../config"),
        ),
        ("claude", "HOME", alias.clone()),
    ] {
        assert_eq!(
            probe(provider, var, &path),
            "native_config_location_untrusted"
        );
    }
    assert!(!marker.exists());
    assert_ne!(
        probe("codex", "CODEX_HOME", &trusted.join("custom")),
        "native_config_location_untrusted"
    );
    assert_eq!(std::fs::read(marker).unwrap(), b"invoked");
}

#[test]
#[cfg(unix)]
fn desktop_reconnect_checks_the_original_broker_before_taking_focus() {
    let dir = short_dir();
    let root = dir.path().join("work");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let root = root.canonicalize().unwrap();
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let mut broker = None;
    let modes = (false, false, false);
    let reconnect = |id: &str| {
        cellix_agent::attach_runtime(
            &root,
            Default::default(),
            modes,
            Some(id),
            || -> std::io::Result<()> { panic!("must not launch") },
        )
    };
    assert!(reconnect(&"0".repeat(32)).is_err());
    let (window, _) = cellix_agent::attach(&root, Default::default(), modes, || {
        broker = Some(start_broker(program, &root, &home));
        Ok(())
    })
    .unwrap();
    let id = window.runtime().unwrap();
    assert!(reconnect(&"0".repeat(32)).is_err());
    assert!(!window.lost());
    let (second, took) = reconnect(id).unwrap();
    assert!(took);
    assert_eq!(second.runtime(), Some(id));
    drop(second);
    drop(window);
    drop(broker);
}

/// Runs `cellix` in `root` with its own home, as the person (no `CELLIX_AGENT`) or as an
/// agent, `stdin` given to it; gives how it ended and what it printed and said.
fn cellix_in(
    root: &std::path::Path,
    home: &std::path::Path,
    args: &[&str],
    (agent, stdin): (Option<&str>, &str),
) -> (bool, String, String) {
    use std::io::Write;
    let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
    command
        .args(args)
        .current_dir(root)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("CELLIX_AGENT")
        .env_remove("CELLIX_SIDE_QUESTION")
        .env_remove("CELLIX_NAME")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(agent) = agent {
        command.env("CELLIX_AGENT", agent);
    }
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A tracked repository with a plan that says where sync stands, in its own home.
fn asked_project() -> (tempfile::TempDir, tempfile::TempDir, std::path::PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "T"]);
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(
        root.join("docs/PLAN.md"),
        "# Plan\n\n## Sync\n\nSync is 3 of 5 steps done; the retry loop is next.\n",
    )
    .unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Plan sync"]);
    let (ok, _, err) = cellix_in(&root, home.path(), &["compass", "track"], (None, ""));
    assert!(ok, "{err}");
    (home, dir, root)
}

/// Ask Compass from a terminal, as an agent asked for status in a chat does: `ask` keeps the
/// question and prints the facts and the rules with its id; `answer` keeps an answer only
/// when its points cite facts or the project's files and its numbers are in them, saying
/// why when it isn't. The kept answer is read back with its question.
#[test]
fn compass_ask_keeps_the_question_and_only_a_cited_answer() {
    let (home, _dir, root) = asked_project();
    let (ok, prompt, err) = cellix_in(
        &root,
        home.path(),
        &["compass", "ask", "Where are we on sync?"],
        (Some("Claude Code"), ""),
    );
    assert!(ok, "{err}");
    assert!(prompt.contains("“Where are we on sync?”"), "{prompt}");
    assert!(prompt.contains("cellix compass answer"), "{prompt}");
    let lines = cellix_review::compass::load(&root);
    let asked = cellix_review::compass_ask::asked(&lines);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].by, "Claude Code");
    let id = asked[0].id.clone();
    let revision = prompt
        .split("\"revision\":\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    let answer = |text: &str| {
        serde_json::json!({"question": id, "revision": revision,
            "points": [{"text": text, "evidence": ["docs/PLAN.md"]}]})
        .to_string()
    };
    let (ok, _, err) = cellix_in(
        &root,
        home.path(),
        &["compass", "answer"],
        (
            Some("Claude Code"),
            &answer("Sync is 4 of 5 steps done, with the retry loop next."),
        ),
    );
    assert!(!ok);
    assert!(err.contains("“4”"), "{err}");
    let (ok, said, err) = cellix_in(
        &root,
        home.path(),
        &["compass", "answer"],
        (
            Some("Claude Code"),
            &answer("Sync is 3 of 5 steps done, with the retry loop next."),
        ),
    );
    assert!(ok, "{err}");
    assert!(said.contains("kept the answer"), "{said}");
    let asked = cellix_review::compass_ask::asked(&cellix_review::compass::load(&root));
    let kept = asked[0]
        .answer
        .as_ref()
        .expect("the answer, with its question");
    assert_eq!(kept.evidence, vec![vec!["docs/PLAN.md".to_string()]]);
    // The prompt for the same question again, by its id.
    let (ok, again, _) = cellix_in(
        &root,
        home.path(),
        &["compass", "ask", "--question", &id],
        (Some("Claude Code"), ""),
    );
    assert!(ok && again.contains("Where are we on sync?"), "{again}");
}

/// The person's answer to Claude Code's question becomes a note waiting for their yes, with
/// the chosen option's description as its reason, without anyone writing it: the hook that
/// sees the tool finish writes it. The session's next edit and commit are linked to it, so
/// `cellix compass why <file>` says why the file is as it is.
#[test]
fn a_hook_notes_the_persons_answer_and_links_the_work_after_it() {
    let (home, _dir, root) = asked_project();
    let hook = |input: serde_json::Value| {
        let (ok, _, err) = cellix_in(
            &root,
            home.path(),
            &["hook", "tool-done"],
            (None, &input.to_string()),
        );
        assert!(ok, "{err}");
    };
    let cwd = root.display().to_string();
    let question = "How long should a shared link last?";
    hook(serde_json::json!({
        "session_id": "s1", "cwd": cwd, "hook_event_name": "PostToolUse",
        "tool_name": "AskUserQuestion",
        "tool_input": {"questions": [{"question": question, "header": "Link lifetime",
            "multiSelect": false,
            "options": [{"label": "A week", "description": "Links that expire leak less"},
                        {"label": "For ever", "description": "Simpler for the people sent them"}]}]},
        "tool_response": {"answers": {question: "A week"}}
    }));
    let notes = cellix_review::compass::notes(&root);
    assert_eq!(notes.len(), 1, "{notes:?}");
    let note = &notes[0];
    assert_eq!(note.title, "Link lifetime: A week");
    assert!(
        note.why.contains("Links that expire leak less"),
        "{}",
        note.why
    );
    assert!(!note.confirmed, "it waits for the person's yes");
    assert_eq!(note.captured.as_deref(), Some("answer"));

    // The session's edit, then its commit.
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/link.rs"), "pub const DAYS: u32 = 7;\n").unwrap();
    std::fs::write(root.join("src/share.rs"), "// shares\n").unwrap();
    hook(serde_json::json!({
        "session_id": "s1", "cwd": cwd, "tool_name": "Edit",
        "tool_input": {"file_path": root.join("src/link.rs").display().to_string()},
        "tool_response": {}
    }));
    // Another session's edit isn't this decision's.
    hook(serde_json::json!({
        "session_id": "s2", "cwd": cwd, "tool_name": "Edit",
        "tool_input": {"file_path": root.join("docs/PLAN.md").display().to_string()},
        "tool_response": {}
    }));
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Links last a week"]);
    hook(serde_json::json!({
        "session_id": "s1", "cwd": cwd, "tool_name": "Bash",
        "tool_input": {"command": "git commit -m 'Links last a week'"},
        "tool_response": {"stdout": ""}
    }));
    let note = cellix_review::compass::notes(&root).remove(0);
    let head = git(&root, &["rev-parse", "--short", "HEAD"]);
    assert_eq!(note.commits, vec![head.trim().to_string()]);
    assert!(
        note.files.contains(&"src/link.rs".to_string()),
        "{:?}",
        note.files
    );
    assert!(
        note.files.contains(&"src/share.rs".to_string()),
        "{:?}",
        note.files
    );
    assert!(
        !note.files.contains(&"docs/PLAN.md".to_string()),
        "{:?}",
        note.files
    );

    let (ok, why, err) = cellix_in(
        &root,
        home.path(),
        &["compass", "why", "src/link.rs"],
        (None, ""),
    );
    assert!(ok, "{err}");
    assert!(why.contains("Link lifetime: A week"), "{why}");
    assert!(why.contains("waiting for your yes"), "{why}");
    let (_, none, _) = cellix_in(
        &root,
        home.path(),
        &["compass", "why", "docs/PLAN.md"],
        (None, ""),
    );
    assert!(none.contains("No decision"), "{none}");
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

/// `cellix --wait` hands a text back to the program that asked, so a file that isn't one is
/// refused before anything is opened, whichever of the files it is, and nothing is written
/// anywhere. A PDF whose bytes are all text was handed back with Markdown after it (#208).
#[test]
fn wait_refuses_a_file_that_isnt_text() {
    fn all_in(folder: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(all_in(&path));
                found.push((path, Vec::new()));
            } else {
                found.push((path.clone(), std::fs::read(path).unwrap()));
            }
        }
        found.sort();
        found
    }
    let dir = tempfile::tempdir().unwrap();
    let (root, home) = (dir.path().join("project"), dir.path().join("home"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    // Its page takes comments as text does, but Markdown after its JSON ends it as a notebook.
    const NOTEBOOK: &[u8] = b"{\"cells\": [], \"metadata\": {}, \"nbformat\": 4}";
    for (name, bytes) in [
        ("a.md", &b"# Plan\n"[..]),
        ("a.pdf", b"%PDF-1.7\n\xff\xfe pages"),
        ("b.pdf", b"%PDF-1.4 all of it text\n"),
        ("scan.PDF", b"all of it text\n"),
        ("paper", b"%PDF-1.4 all of it text\n"),
        ("shot.png", b"\x89PNG\r\n\x1a\n\xff"),
        ("data.bin", b"\xff\xfe\x00\x01"),
        ("book.ipynb", NOTEBOOK),
    ] {
        std::fs::write(root.join(name), bytes).unwrap();
    }
    // A link says nothing of what it leads to.
    let mut asked = vec![
        (vec!["a.pdf"], "a.pdf"),
        (vec!["b.pdf"], "b.pdf"),
        (vec!["a.md", "b.pdf"], "b.pdf"),
        (vec!["b.pdf", "a.md"], "b.pdf"),
        (vec!["scan.PDF"], "scan.PDF"),
        (vec!["paper"], "paper"),
        (vec!["shot.png"], "shot.png"),
        (vec!["data.bin"], "data.bin"),
        (vec!["book.ipynb"], "book.ipynb"),
        (vec!["../other/book.ipynb"], "../other/book.ipynb"),
    ];
    let other = dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("book.ipynb"), NOTEBOOK).unwrap();
    #[cfg(unix)]
    {
        std::fs::write(root.join("words.png"), "all of it text\n").unwrap();
        for (target, link) in [("scan.PDF", "note"), ("words.png", "drawing")] {
            std::os::unix::fs::symlink(root.join(target), root.join(link)).unwrap();
            asked.push((vec!["a.md", link], link));
            asked.push((vec![link, "a.md"], link));
        }
        // Outside the project too, where a notebook was handed back broken.
        std::os::unix::fs::symlink(other.join("book.ipynb"), root.join("link.md")).unwrap();
        asked.push((vec!["a.md", "link.md"], "link.md"));
        asked.push((vec!["link.md", "a.md"], "link.md"));
        // And one named as a PDF that leads to text.
        std::os::unix::fs::symlink(root.join("a.md"), root.join("link.pdf")).unwrap();
        asked.push((vec!["link.pdf"], "link.pdf"));
    }
    let before = all_in(dir.path());
    for (files, named) in asked {
        let output = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .current_dir(&root)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("TMPDIR", &home)
            .arg("--wait")
            .args(&files)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(!output.status.success(), "{files:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).trim_end(),
            format!("cellix: --wait hands back text files; open {named} with: cellix {named}")
        );
        assert!(output.stdout.is_empty(), "no screen was opened: {files:?}");
        assert!(
            all_in(dir.path()) == before,
            "something was written: {files:?}"
        );
    }
}

/// How long anything of the machine's reader may take on a busy machine: its next line, and its
/// end once nobody reads it.
#[cfg(unix)]
const READER_MOST: std::time::Duration = std::time::Duration::from_secs(20);

/// The lines of `from` as they come, read on a thread of their own so that none is waited for
/// without end. It's closed at the first line that comes once nobody takes them.
#[cfg(unix)]
fn lines_of(from: impl std::io::Read + Send + 'static) -> std::sync::mpsc::Receiver<String> {
    use std::io::BufRead;
    let (tell, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(from).lines() {
            if line
                .map(|line| tell.send(line))
                .is_ok_and(|sent| sent.is_ok())
            {
                continue;
            }
            break;
        }
    });
    lines
}

/// `cellix --desktop-sessions machine` as Desktop starts it, with its input and its lines.
#[cfg(unix)]
fn machine_lines(
    errors: std::process::Stdio,
) -> (
    KillOnDrop,
    std::process::ChildStdin,
    std::sync::mpsc::Receiver<String>,
) {
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["--desktop-sessions", "machine"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(errors)
        .spawn()
        .unwrap();
    let input = child.stdin.take().unwrap();
    let lines = lines_of(child.stdout.take().unwrap());
    (KillOnDrop(child), input, lines)
}

/// The machine's readings come a line each, after one that says their form. What's written to
/// their reader changes nothing, and it ends as its input or its output is closed.
#[cfg(unix)]
#[test]
fn the_machines_readings_end_with_who_reads_them() {
    use std::io::Write;
    use std::time::Instant;

    use cellix_components::machine::{FORM, busy_of, version_of};

    for close_input in [true, false] {
        let (mut child, mut input, lines) = machine_lines(std::process::Stdio::null());
        let form = lines.recv_timeout(READER_MOST).unwrap();
        assert_eq!(version_of(&form), Some(FORM));
        input.write_all(b"stop 1\n").unwrap();
        for _ in 0..2 {
            let line = lines.recv_timeout(READER_MOST).unwrap();
            let busy = busy_of(&line).unwrap_or_else(|| panic!("no reading: {line}"));
            assert!(busy.machine.cores > 0 && busy.machine.memory_total.is_some());
        }
        assert!(child.0.try_wait().unwrap().is_none(), "it runs on");
        // Whichever is closed, the other is still held.
        let _held: Box<dyn std::any::Any> = if close_input {
            drop(input);
            Box::new(lines)
        } else {
            drop(lines);
            Box::new(input)
        };
        let closed = Instant::now();
        let ended = loop {
            if let Some(ended) = child.0.try_wait().unwrap() {
                break ended;
            }
            assert!(closed.elapsed() < READER_MOST, "input {close_input}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(ended.success(), "{ended}, input {close_input}");
    }
}

/// Stands for Desktop: reads the machine, says so, and stays. The reader has this one's own pipe
/// for errors, which is closed once both have ended.
#[cfg(unix)]
#[test]
#[ignore = "only started by the test below, which kills it"]
fn reads_the_machine_till_its_killed() {
    let (_child, _input, lines) = machine_lines(std::process::Stdio::inherit());
    for _ in 0..2 {
        lines.recv_timeout(READER_MOST).unwrap();
    }
    println!("\nit reads");
    std::thread::sleep(std::time::Duration::from_secs(120));
}

/// Desktop killed outright closes nothing itself, and its reader of the machine still ends. That's
/// seen by the pipe both were given, never by a number, which may be another's by then.
#[cfg(unix)]
#[test]
fn the_machines_reader_doesnt_outlive_a_desktop_thats_killed() {
    use std::process::Stdio;
    use std::sync::mpsc::TryRecvError;
    use std::time::Instant;

    let mut desktop = KillOnDrop(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "reads_the_machine_till_its_killed"])
            .args(["--ignored", "--nocapture"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut errors = desktop.0.stderr.take().unwrap();
    let (tell, both_ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Only its end says both have: a pipe that can't be read says nothing.
        if std::io::copy(&mut errors, &mut std::io::sink()).is_ok() {
            let _ = tell.send(());
        }
    });
    let said = lines_of(desktop.0.stdout.take().unwrap());
    let began = Instant::now();
    while said.recv_timeout(READER_MOST).expect("it never read") != "it reads" {
        assert!(began.elapsed() < READER_MOST * 3, "it never read");
    }
    assert_eq!(both_ended.try_recv(), Err(TryRecvError::Empty), "both run");
    desktop.0.kill().unwrap();
    desktop.0.wait().unwrap();
    let ended = both_ended.recv_timeout(READER_MOST);
    assert_eq!(ended, Ok(()), "its reader outlived it");
}

/// A project with one commit whose next checkpoint hangs in a filter, till `.git/go` is there or
/// a minute is over. The filter says its process in `.git/hung`.
#[cfg(unix)]
fn stuck_project() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join("kept.txt"), "kept\n").unwrap();
    git(&root, &["add", "kept.txt"]);
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    git(&root, &[&who[..], &["commit", "-qm", "init"]].concat());
    let filter = "echo $$ > .git/hung; n=0; \
        while [ ! -f .git/go ] && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done; cat";
    git(&root, &["config", "filter.slow.clean", filter]);
    std::fs::create_dir_all(root.join(".git/info")).unwrap();
    std::fs::write(root.join(".git/info/attributes"), "kept.txt filter=slow\n").unwrap();
    std::fs::write(root.join("kept.txt"), "changed by the person\n").unwrap();
    (dir, root)
}

/// What checkpoints a project has, by what each is called.
#[cfg(unix)]
fn checkpoints(root: &std::path::Path) -> String {
    let format = "--format=%(contents:subject)";
    git(root, &["for-each-ref", format, "refs/cellix/"])
}

/// The process a hook has its checkpoint taken by, asked for one that's too late at `until`.
#[cfg(unix)]
fn checkpointer(root: &std::path::Path) -> KillOnDrop {
    checkpointer_by(root, None)
}

/// The same, with the programs in `first` before the others of those names.
#[cfg(unix)]
fn checkpointer_by(root: &std::path::Path, first: Option<&std::path::Path>) -> KillOnDrop {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let paths = first.map(std::path::Path::to_path_buf).into_iter();
    let paths = std::env::join_paths(paths.chain(std::env::split_paths(&path))).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .env("PATH", paths)
        .arg(cellix_agent::checkpoint::SERVE)
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    KillOnDrop(child)
}

#[cfg(unix)]
fn ask_for(child: &mut KillOnDrop, until: std::time::Duration) -> std::process::ChildStdin {
    use std::io::Write;
    let mut asking = child.0.stdin.take().unwrap();
    let asked = serde_json::json!({"label": "Add a page", "until": until.as_millis() as u64});
    writeln!(asking, "{asked}").unwrap();
    asking
}

/// A prompt hook lets its agent begin after a few seconds, and a checkpoint that hangs is never
/// made after that: it would hold what the agent wrote by then, and Undo leave it in. The hook
/// itself is back in time, with the comments it carries, and has logged the prompt once, as one
/// without a checkpoint (#398).
#[cfg(unix)]
#[test]
fn a_hooks_checkpoint_that_hangs_is_never_made_late() {
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    let (_dir, root) = stuck_project();
    let comment = cellix_review::Comment {
        file: "kept.txt".into(),
        line: 1,
        text: "why this?".into(),
        ..Default::default()
    };
    let shared = Arc::new(Mutex::new(vec![comment]));
    let _server = cellix_agent::start(&root, shared).unwrap();
    let input = format!(
        r#"{{"prompt":"Add a page","cwd":{:?},"session_id":"s"}}"#,
        root.to_str().unwrap()
    );
    let before = cellix_review::tasks::now();
    let began = Instant::now();
    let mut hook = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["hook", "prompt"])
        .current_dir(&root)
        .env_remove("CELLIX_SIDE_QUESTION")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut asking = hook.stdin.take().unwrap();
    asking.write_all(input.as_bytes()).unwrap();
    drop(asking);
    let output = hook.wait_with_output().unwrap();
    let took = began.elapsed();
    assert!(output.status.success());
    assert!(took < Duration::from_secs(9), "{took:?}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("why this?"), "{said}");
    assert!(root.join(".git/hung").exists(), "the checkpoint never hung");

    // The hook is back, so the agent works; then what hung could get on.
    std::fs::write(root.join("agents.txt"), "by the agent\n").unwrap();
    std::fs::write(root.join(".git/go"), "").unwrap();
    let watched = Instant::now();
    while watched.elapsed() < Duration::from_secs(3) {
        assert_eq!(checkpoints(&root), "", "it was made after all");
        std::thread::sleep(Duration::from_millis(50));
    }
    let events = cellix_review::tasks::load(&root);
    let prompts: Vec<_> = (events.iter())
        .filter_map(|event| match event {
            cellix_review::tasks::Event::Prompt { at, commit, .. } => Some((*at, commit.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(prompts.len(), 1, "{events:?}");
    assert_eq!(prompts[0].1, None);
    // By the time it was sent, once the hook had waited, not by when it was asked.
    assert!(prompts[0].0 >= before + 2_900, "{} {before}", prompts[0].0);
    filled(&root);
    assert_eq!(checkpoints(&root), "", "reading for the next made one");
}

/// The process that takes a hook's checkpoint, stopped before it has done anything and carried on
/// once the time is over and the agent has written, makes none (#398). In time, it makes one.
#[cfg(unix)]
#[test]
fn a_hooks_checkpoint_carried_on_too_late_is_never_made() {
    use cellix_agent::checkpoint::clock;
    use std::io::Read;
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join("notes.txt"), "the person's\n").unwrap();
    // A hook that's gone by then has nothing read for a next prompt either.
    let slot = root.join(".git/cellix-index2.fill.held");
    for (late, gone) in [(true, true), (true, false), (false, false)] {
        let mut child = checkpointer(&root);
        let pid = child.0.id() as i32;
        let signal = |signal| {
            // SAFETY: signals this test's own child, which isn't reaped yet.
            assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        };
        signal(libc::SIGSTOP);
        let wait = Duration::from_millis(if late { 300 } else { 60_000 });
        let mut asking = Some(ask_for(&mut child, clock() + wait));
        std::thread::sleep(Duration::from_millis(500));
        std::fs::write(root.join("agents.txt"), "by the agent\n").unwrap();
        if gone {
            asking = None;
        }
        signal(libc::SIGCONT);
        let mut said = String::new();
        let mut out = child.0.stdout.take().unwrap();
        out.read_to_string(&mut said).unwrap();
        drop(asking);
        assert!(!gone || !slot.exists(), "it's read for nobody");
        assert_eq!(said.contains("Saved"), !late, "{said}");
        assert_eq!(checkpoints(&root).lines().count(), usize::from(!late));
    }
}

/// A hook that goes once its time was up, while git is still being ended, has nothing read for a
/// next prompt either: by its end of the pipe it asked through, and by the one it's answered
/// through. With both there, it's read (codex-review on #398).
#[cfg(unix)]
#[test]
fn a_hook_killed_as_its_git_is_ended_has_nothing_read() {
    use cellix_agent::checkpoint::clock;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let found = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(found.stdout).unwrap();
    let mut cases = vec!["neither", "hearing", "asking"];
    // More with each try, for each case anew.
    let least = Duration::from_secs(3);
    let mut time = least;
    while let Some(gone) = cases.last().copied() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        git(&root, &["init", "-q"]);
        std::fs::write(root.join("notes.txt"), "the person's\n").unwrap();
        git(&root, &["add", "notes.txt"]);
        // The git that reads the files hangs, and doesn't go when it's asked to: it says that it
        // was, and is ended a second later. It hangs once it can hear.
        let programs = tempfile::tempdir().unwrap();
        let script = format!(
            "#!/bin/sh\ncase \" $* \" in *\" add -u \"*)\n\
             trap 'echo > \"{0}/told\"' TERM; echo > '{0}/hung'; n=0;\n\
             while [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done; exit 1;; esac\n\
             exec '{1}' \"$@\"\n",
            programs.path().display(),
            real.trim()
        );
        let wrapper = programs.path().join("git");
        std::fs::write(&wrapper, script).unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut child = checkpointer_by(&root, Some(programs.path()));
        let mut asking = Some(ask_for(&mut child, clock() + time));
        let mut hearing = child.0.stdout.take();
        assert!(hearing.is_some());
        let began = Instant::now();
        let (hung, told) = (programs.path().join("hung"), programs.path().join("told"));
        while !told.exists() && (hung.exists() || child.0.try_wait().unwrap().is_none()) {
            let most = time + Duration::from_secs(30);
            assert!(began.elapsed() < most, "hung: {}", hung.exists());
            std::thread::sleep(Duration::from_millis(5));
        }
        if !told.exists() {
            // Looked at again, as it may have hung since, and the child ended without telling it.
            assert!(!hung.exists(), "it hung and was never told");
            // On a busy machine its time was up before that git began, which shows nothing.
            time *= 3;
            assert!(time < Duration::from_secs(60), "git never came to hang");
            continue;
        }
        // Told to go for its time alone, as both ends are there till now.
        match gone {
            "asking" => drop(asking.take()),
            "hearing" => drop(hearing.take()),
            _ => {}
        }
        while child.0.try_wait().unwrap().is_none() {
            assert!(began.elapsed() < Duration::from_secs(90), "still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        let read = root.join(".git/cellix-index2.fill.held").exists();
        assert_eq!(read, gone == "neither", "gone: {gone}");
        assert_eq!(checkpoints(&root), "", "gone: {gone}");
        drop((asking, hearing));
        cases.pop();
        time = least;
    }
}

/// A hook that's killed takes its checkpoint with it: the process that takes it ends its git and
/// what that started, and makes nothing, though there would be time (#398).
#[cfg(unix)]
#[test]
fn a_checkpoint_whose_hook_is_gone_is_never_made() {
    use std::time::{Duration, Instant};

    let (_dir, root) = stuck_project();
    let mut child = checkpointer(&root);
    let until = cellix_agent::checkpoint::clock() + Duration::from_secs(600);
    let asking = ask_for(&mut child, until);
    let within = |what: &str, done: &mut dyn FnMut() -> bool| {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(30), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let hung = root.join(".git/hung");
    let mut filter = 0;
    within("the checkpoint never hung", &mut || {
        let said = std::fs::read_to_string(&hung).unwrap_or_default();
        filter = said.trim().parse().unwrap_or(0);
        filter != 0
    });
    // What the end of the hook's process does.
    drop(asking);
    within("it's still there", &mut || {
        matches!(child.0.try_wait(), Ok(Some(_)))
    });
    // SAFETY: signal 0 only asks whether the process is there.
    within("its filter still runs", &mut || unsafe {
        libc::kill(filter, 0) != 0
    });
    // Nobody holds the index kept for the next one, and nothing of this one's own is left.
    let held = std::fs::File::open(root.join(".git/cellix-index2.held")).unwrap();
    held.try_lock().expect("it's held");
    drop(held);
    let left: Vec<_> = (std::fs::read_dir(root.join(".git")).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("cellix-index-"))
        .collect();
    assert_eq!(left, [""; 0]);
    std::fs::write(root.join(".git/go"), "").unwrap();
    assert_eq!(checkpoints(&root), "");
}

/// A prompt that begins as an option does is a prompt: its checkpoint is called by it (#398).
#[cfg(unix)]
#[test]
fn a_prompt_that_reads_as_an_option_has_its_checkpoint() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    let asked = ["--warm", cellix_agent::checkpoint::SERVE];
    for prompt in asked {
        std::fs::write(root.join("notes.txt"), prompt).unwrap();
        let input = serde_json::json!({"prompt": prompt, "cwd": root, "session_id": "s"});
        let mut hook = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["hook", "prompt"])
            .current_dir(&root)
            .env_remove("CELLIX_SIDE_QUESTION")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut asking = hook.stdin.take().unwrap();
        asking.write_all(input.to_string().as_bytes()).unwrap();
        drop(asking);
        assert!(hook.wait().unwrap().success());
    }
    let saved = checkpoints(&root);
    assert_eq!(saved.lines().collect::<Vec<_>>(), asked);
}

/// Runs the prompt hook of the program `exe` in `root`, with `path` before the PATH, if given.
#[cfg(unix)]
fn prompt_hook(
    exe: &std::path::Path,
    root: &std::path::Path,
    session: &str,
    path: Option<&std::path::Path>,
) -> std::process::Child {
    use std::io::Write;
    let input = serde_json::json!({"prompt": session, "cwd": root, "session_id": session});
    let mut command = Command::new(exe);
    command
        .args(["hook", "prompt"])
        .current_dir(root)
        .env_remove("CELLIX_SIDE_QUESTION")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null());
    if let Some(first) = path {
        let rest = std::env::var_os("PATH").unwrap_or_default();
        let paths = std::iter::once(first.to_path_buf()).chain(std::env::split_paths(&rest));
        command.env("PATH", std::env::join_paths(paths).unwrap());
    }
    let mut hook = command.spawn().unwrap();
    let mut asking = hook.stdin.take().unwrap();
    asking.write_all(input.to_string().as_bytes()).unwrap();
    hook
}

/// Cellix under another name has the same limits: a copy waited for its checkpoint for ever
/// (codex-review on #398).
#[cfg(unix)]
#[test]
fn a_renamed_cellixs_hook_isnt_held_by_its_checkpoint() {
    use std::time::{Duration, Instant};
    let (_dir, root) = stuck_project();
    let named = tempfile::tempdir().unwrap();
    let exe = named.path().join("cellix-next");
    std::fs::copy(env!("CARGO_BIN_EXE_cellix"), &exe).unwrap();
    let mut hook = KillOnDrop(prompt_hook(&exe, &root, "one", None));
    let began = Instant::now();
    while hook.0.try_wait().unwrap().is_none() {
        assert!(began.elapsed() < Duration::from_secs(20), "it's held");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(checkpoints(&root), "");
    filled(&root);
}

/// Two agents' hooks: the first has its tree, and before it's done the other's is and that agent
/// has written. The first's turn is logged later, by its line and its time, with a tree from
/// before the other's work, so it isn't undone to, nor when the log is read again (codex-review
/// on #398). Here the first's git waits as it makes the commit.
#[cfg(unix)]
#[test]
fn a_hooks_checkpoint_another_hook_went_past_begins_no_turn() {
    use cellix_review::tasks;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join("notes.txt"), "the person's\n").unwrap();
    let programs = tempfile::tempdir().unwrap();
    let found = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(found.stdout).unwrap();
    // Half a minute at most; by then it's too late for it anyway.
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in *\" -t commit \"*) echo > '{0}/held'; n=0;\n\
         while [ ! -e '{0}/go' ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done;; esac\n\
         exec '{1}' \"$@\"\n",
        programs.path().display(),
        real.trim()
    );
    let wrapper = programs.path().join("git");
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let mut first = KillOnDrop(prompt_hook(exe, &root, "first", Some(programs.path())));
    let began = Instant::now();
    while !programs.path().join("held").exists() {
        assert!(began.elapsed() < Duration::from_secs(30), "never held");
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut other = KillOnDrop(prompt_hook(exe, &root, "other", None));
    assert!(other.0.wait().unwrap().success());
    std::fs::write(root.join("b.rs"), "by the other\n").unwrap();
    std::fs::write(programs.path().join("go"), "").unwrap();
    assert!(first.0.wait().unwrap().success());

    let turns = || -> Vec<(String, bool)> {
        let events = tasks::load(&root);
        let tasks = tasks::tasks(&events, |_| None);
        let turns = tasks.iter().flat_map(|task| task.turns());
        let mut turns: Vec<_> = turns
            .map(|t| (t.at, t.text.clone(), t.can_undo()))
            .collect();
        turns.sort();
        turns
            .into_iter()
            .map(|(_, text, can)| (text, can))
            .collect()
    };
    // The case itself: the first has a checkpoint, made in time, without the other's work, and
    // comes last by its line and by its time.
    let events = tasks::load(&root);
    let logged = |name: &str| {
        let (line, commit) = (events.iter().enumerate())
            .find_map(|(line, event)| match event {
                tasks::Event::Prompt { text, commit, .. } if text == name => {
                    Some((line, commit.clone()))
                }
                _ => None,
            })
            .unwrap();
        (line, commit.expect("no checkpoint"))
    };
    let (first_line, held) = logged("first");
    assert!(first_line > logged("other").0);
    let files = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-tree", "-r", "--name-only", &held])
        .output()
        .unwrap();
    let files = String::from_utf8(files.stdout).unwrap();
    assert!(files.lines().any(|file| file == "notes.txt"), "{files}");
    assert!(files.lines().all(|file| file != "b.rs"), "{files}");
    let refused = [("other".to_string(), false), ("first".to_string(), false)];
    assert_eq!(turns(), refused);
    assert_eq!(turns(), refused, "read again");
    // One nothing goes past can be undone.
    let mut last = KillOnDrop(prompt_hook(exe, &root, "last", None));
    assert!(last.0.wait().unwrap().success());
    assert_eq!(turns()[2], ("last".to_string(), true));
}

/// Waits for the reading that follows a checkpoint with too little time to end, letting go of
/// what holds a stuck project's git.
#[cfg(unix)]
fn filled(root: &std::path::Path) {
    use std::time::{Duration, Instant};
    std::fs::write(root.join(".git/go"), "").unwrap();
    let began = Instant::now();
    // Not looked at as it's made, or this would have it in place of what it waits for.
    while !root.join(".git/cellix-index2.fill.held").exists() {
        assert!(began.elapsed() < Duration::from_secs(30), "it never began");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    loop {
        let slot = std::fs::File::open(root.join(".git/cellix-index2.fill.held"));
        if slot.is_ok_and(|slot| slot.try_lock().is_ok()) {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(90), "it never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A project that takes longer to read than a hook may wait has no checkpoint for its first
/// prompt, and one for the next: it's read once the agent is at work (#398).
#[cfg(unix)]
#[test]
fn a_slow_projects_next_prompt_has_a_checkpoint() {
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "filter.slow.clean", "sleep 0.5; cat"]);
    std::fs::create_dir_all(root.join(".git/info")).unwrap();
    std::fs::write(root.join(".git/info/attributes"), "*.txt filter=slow\n").unwrap();
    // Unchanged for long, so nothing has git read one twice.
    let long_ago = SystemTime::now() - Duration::from_secs(3600);
    for n in 0..16 {
        let file = std::fs::File::create(root.join(format!("{n}.txt"))).unwrap();
        file.set_modified(long_ago).unwrap();
    }
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let mut first = KillOnDrop(prompt_hook(exe, &root, "first", None));
    assert!(first.0.wait().unwrap().success());
    filled(&root);
    assert_eq!(checkpoints(&root), "", "the first had too little time");
    let mut next = KillOnDrop(prompt_hook(exe, &root, "next", None));
    assert!(next.0.wait().unwrap().success());
    assert_eq!(checkpoints(&root).trim(), "next");
    let tree = git(
        &root,
        &["for-each-ref", "--format=%(objectname)", "refs/cellix/"],
    );
    let files = git(&root, &["ls-tree", "-r", "--name-only", tree.trim()]);
    assert_eq!(
        files.lines().filter(|file| file.ends_with(".txt")).count(),
        16
    );
}

/// The same where there was a checkpoint and every file has changed since: they're read again for
/// the next, or each prompt from then on would run out of time over them (codex-review on #398).
#[cfg(unix)]
#[test]
fn a_slow_projects_changed_files_are_in_the_checkpoint_after_next() {
    use std::io::Write;
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "filter.slow.clean", "cat"]);
    std::fs::create_dir_all(root.join(".git/info")).unwrap();
    std::fs::write(root.join(".git/info/attributes"), "*.txt filter=slow\n").unwrap();
    let written = |words: &str, ago: u64| {
        for n in 0..16 {
            let mut file = std::fs::File::create(root.join(format!("{n}.txt"))).unwrap();
            file.write_all(words.as_bytes()).unwrap();
            let moment = SystemTime::now() - Duration::from_secs(ago);
            file.set_modified(moment).unwrap();
        }
    };
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_cellix"));
    let prompt = |label: &str| {
        let mut hook = KillOnDrop(prompt_hook(exe, &root, label, None));
        assert!(hook.0.wait().unwrap().success());
    };
    written("old words\n", 3600);
    prompt("first");
    assert_eq!(checkpoints(&root).trim(), "first");
    git(&root, &["config", "filter.slow.clean", "sleep 0.5; cat"]);
    written("new words\n", 1800);
    prompt("second");
    filled(&root);
    assert_eq!(checkpoints(&root).trim(), "first", "too little time");
    prompt("third");
    let format = "--format=%(objectname) %(contents:subject)";
    let made = git(&root, &["for-each-ref", format, "refs/cellix/"]);
    let third = made.lines().find_map(|line| line.strip_suffix(" third"));
    let third = third.expect("no checkpoint");
    for n in 0..16 {
        let words = git(&root, &["show", &format!("{third}:{n}.txt")]);
        assert_eq!(words.trim(), "new words", "{n}.txt");
    }
}
