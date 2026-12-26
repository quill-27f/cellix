//! Sessions that outlive Cellix, through the real binary acting as their host. Unix only:
//! Windows has no host yet.
#![cfg(unix)]

#[cfg(unix)]
#[path = "support/signal.rs"]
mod signal;
#[path = "../src/test_program.rs"]
mod test_program;

use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use cellix::hold::{self, Held, Job};

fn job(name: &str, script: &str, folder: &Path) -> Job {
    Job {
        name: name.to_string(),
        argv: vec!["sh".to_string(), "-c".to_string(), script.to_string()],
        env: vec!["CELLIX_MARK=seen".to_string()],
        folder: folder.to_path_buf(),
        size: (80, 24),
        pixels: (0, 0),
        member: None,
    }
}

fn start(folder: &Path, job: &Job) -> Held {
    hold::start(Path::new(env!("CARGO_BIN_EXE_cellix")), folder, job).unwrap()
}

fn attach(held: &Held) -> (Receiver<Vec<u8>>, Receiver<()>) {
    let (output, seen) = channel();
    let (done, over) = channel();
    held.listen(output, move || {
        let _ = done.send(());
    })
    .unwrap();
    (seen, over)
}

/// Waits until the host's socket answers, so it's running what it was given.
fn wait_running(folder: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while hold::left_running(folder).is_empty() {
        assert!(Instant::now() < deadline, "the host never started");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[track_caller]
fn read_until(seen: &Receiver<Vec<u8>>, wanted: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut text = String::new();
    while Instant::now() < deadline {
        let bytes = match seen.recv_timeout(Duration::from_millis(100)) {
            Ok(bytes) => bytes,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                panic!("stream ended before {wanted} in: {text}")
            }
        };
        text.push_str(&String::from_utf8_lossy(&bytes));
        if text.contains(wanted) {
            return text;
        }
    }
    panic!("no {wanted} in: {text}");
}

#[test]
fn a_program_runs_on_with_nobody_attached_and_shows_what_it_did() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = "echo first $CELLIX_MARK; read line; echo got $line; sleep 30";
    let held = start(&folder, &job("Shell", script, dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "first seen");
    held.keys().unwrap().write_all(b"hello\n").unwrap();
    read_until(&seen, "got hello");
    let socket = held.socket.clone();
    drop(seen);
    drop(held);

    // A new Cellix looks in the same folder, and finds it with what it wrote.
    let running = hold::left_running(&folder);
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].0, "Shell");
    let again = Held::connect(&socket).unwrap();
    let (seen, _) = attach(&again);
    let text = read_until(&seen, "got hello");
    assert!(text.contains("first seen"), "{text}");
    again.kill();
}

#[test]
fn a_program_that_ends_while_nobody_is_attached_is_told_about_later() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Job", "echo finished; exit 0", dir.path()));
    let socket = held.socket.clone();
    drop(held);
    std::thread::sleep(Duration::from_millis(500));
    let again = Held::connect(&socket).unwrap();
    let (seen, over) = attach(&again);
    read_until(&seen, "finished");
    over.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !hold::left_running(&folder).is_empty() {
        assert!(Instant::now() < deadline, "the host should have gone");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stopping_a_held_program_ends_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Long", "echo up; sleep 60", dir.path()));
    let (seen, over) = attach(&held);
    read_until(&seen, "up");
    held.kill();
    over.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn a_new_size_reaches_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = "trap 'stty size' WINCH; echo ready; sleep 5 & wait; sleep 5";
    let held = start(&folder, &job("Size", script, dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "ready");
    held.resize((100, 30), (1000, 600));
    read_until(&seen, "30 100");
    held.kill();
}

/// A host whose socket is gone, as when the folder holding it was cleared, keeps its program
/// running: Cellix never ends a program by itself (batch 5 review), and a look that found no
/// socket may have come at a bad moment. One still connected can stop it.
#[test]
fn a_host_runs_on_when_its_socket_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Left", "echo up; sleep 600", dir.path()));
    let (seen, over) = attach(&held);
    read_until(&seen, "up");
    let pid = std::fs::read_to_string(held.socket.with_extension("pid")).unwrap();
    let pid: i32 = pid.trim().parse().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    // Four of the host's looks, each of which ended it before.
    std::thread::sleep(Duration::from_secs(2));
    assert!(running(pid), "the program was ended with its socket gone");
    held.kill();
    over.recv_timeout(Duration::from_secs(10))
        .expect("the host never ended once stopped");
    let deadline = Instant::now() + Duration::from_secs(10);
    while running(pid) {
        assert!(Instant::now() < deadline, "the program outlived its stop");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether process `pid` is there.
/// Whether process `pid` runs a command holding `words`.
fn runs_script(pid: i32, words: &str) -> bool {
    std::process::Command::new("ps")
        .args(["-ww", "-o", "command=", "-p", &pid.to_string()])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(words))
}

fn running(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Two starts can come to the same name, as two in one process in the same fraction of a
/// second: the second never writes over the first's notes, and the host it's handed is its
/// own, never the first's, whose input and stop would have gone there (noend fixes' review, 1).
#[test]
fn a_start_never_takes_a_name_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let mut end = EndHeld::new();
    let first = start(
        &folder,
        &job("First", "echo first-up; sleep 600", dir.path()),
    );
    end.hold(&first);
    let (seen, _) = attach(&first);
    read_until(&seen, "first-up");
    let name = first
        .socket
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let notes = std::fs::read(first.socket.with_extension("json")).unwrap();

    let second = hold::start_named(
        Path::new(env!("CARGO_BIN_EXE_cellix")),
        &folder,
        &job("Second", "echo second-up; sleep 600", dir.path()),
        [name.clone(), format!("{name}-again")],
    )
    .unwrap();
    end.hold(&second);
    assert_ne!(
        second.socket, first.socket,
        "the second took the first's name"
    );
    assert_eq!(
        std::fs::read(first.socket.with_extension("json")).unwrap(),
        notes,
        "the first's notes were written over"
    );
    let (again, _) = attach(&second);
    read_until(&again, "second-up");
}

/// A host ending takes away its socket and the files beside it only while the socket at its
/// path is the one it bound: one bound there since, with its own notes, is another host's,
/// which taking it away would end (batch 5 review, 2).
#[test]
fn a_host_ending_leaves_a_socket_bound_again_at_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("First", "echo up; sleep 600", dir.path()));
    let (seen, over) = attach(&held);
    read_until(&seen, "up");
    let socket = held.socket.clone();
    let host = cellix_agent::route::socket_peer(&socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process") as i32;
    std::fs::remove_file(&socket).unwrap();
    let _other = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::fs::write(socket.with_extension("json"), "another's").unwrap();
    held.kill();
    over.recv_timeout(Duration::from_secs(10))
        .expect("the host never ended once stopped");
    // Its process gone, whatever it took away, it has.
    let deadline = Instant::now() + Duration::from_secs(10);
    while running(host) {
        assert!(Instant::now() < deadline, "the host outlived its stop");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(socket.exists(), "the other host's socket was taken away");
    assert_eq!(
        std::fs::read_to_string(socket.with_extension("json")).unwrap(),
        "another's"
    );
}

/// A host started under a test keeps the test's name beside its socket, from
/// `CELLIX_TEST_NAME`, so one left running says in the guard's log which test left it: two
/// that Desktop's tests left held a shell in a removed folder, named only by that folder.
#[test]
fn a_host_keeps_the_name_of_the_test_that_started_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let socket = folder.join("1-2.sock");
    let named = job("Named", "echo up; sleep 600", &work);
    std::fs::write(
        socket.with_extension("json"),
        serde_json::to_vec(&named).unwrap(),
    )
    .unwrap();
    // Started here, the host is this child: its exit is read from it, never from a number
    // that could be another process's by then.
    let mut host = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("session-host")
        .arg(&socket)
        .env("CELLIX_TEST_NAME", "desktop::tests::a_leaky_one")
        // Not the test's own output: a host left running would hold it, and what reads the
        // run through it, open (claude-review of 99f7baec, 1).
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Serving: its socket answers, which it does once it has written what it keeps.
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::os::unix::net::UnixStream::connect(&socket).is_err() {
        if let Some(status) = host.try_wait().unwrap() {
            panic!("the host ended before serving: {status}");
        }
        assert!(Instant::now() < deadline, "the host never answered");
        std::thread::sleep(Duration::from_millis(20));
    }
    let said =
        std::fs::read_to_string(socket.with_extension("test")).expect("the host kept no name");
    assert_eq!(said, "desktop::tests::a_leaky_one");
    let program: i32 = std::fs::read_to_string(socket.with_extension("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // SAFETY: signal 0 only asks whether the process is there.
    let program_running = || unsafe { libc::kill(program, 0) } == 0;
    assert!(program_running());
    // Ended as a test's teardown ends what it started, through a connection of its own:
    // Cellix ends no session by itself, and a host outlives its socket's folder.
    Held::connect(&socket).unwrap().kill();
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = host.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            // Its own child, not yet waited for, so the number is still the host's.
            let _ = host.kill();
            let _ = host.wait();
            panic!("the host ran on once asked to stop");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "the host ended with {status}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while program_running() {
        assert!(
            Instant::now() < deadline,
            "the program ran on after its host ended"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_dead_host_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("9-9.sock"), "").unwrap();
    std::fs::write(folder.join("9-9.json"), "{}").unwrap();
    assert!(hold::left_running(&folder).is_empty());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

#[test]
fn a_host_that_dies_with_the_machine_leaves_what_resumes_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    // The program learns where it's held, as an agent's hooks do, and leaves word there.
    let script = r#"echo working on it; printf '{"agent":"Claude Code","session":"abc-123"}' > "${CELLIX_HELD%.sock}.agent"; echo noted; sleep 60"#;
    let held = start(&folder, &job("Claude Code", script, dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "noted");
    let socket = held.socket.clone();
    drop(seen);
    drop(held);

    // The machine goes down: the host dies without finishing, and its program with it.
    let host = cellix_agent::route::socket_peer(&socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process");
    let program = std::fs::read_to_string(socket.with_extension("pid")).unwrap();
    let program: i32 = program.trim().parse().unwrap();
    // Kept while they're surely the test's own (the host answers on its socket, and the
    // program it runs said its number there), then killed only while each is still the one
    // kept: neither is the test's child, to be asked with try_wait.
    let host = signal::Kept::new(host, env!("CARGO_BIN_EXE_cellix"));
    let program_kept = signal::Kept::new(program as u32, "sleep 60");
    let went = signal::Kept::signal_all(&[&host, &program_kept], libc::SIGKILL);
    assert!(went[0], "{host:?} ended before the kill");
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::os::unix::net::UnixStream::connect(&socket).is_ok() || running(program) {
        assert!(Instant::now() < deadline, "the host should have died");
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(hold::left_running(&folder).is_empty());
    let stopped = hold::stopped(&folder);
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    let stopped = &stopped[0];
    assert_eq!(stopped.job.name, "Claude Code");
    assert_eq!(stopped.job.folder, dir.path());
    let output = String::from_utf8_lossy(&stopped.output);
    assert!(output.contains("working on it"), "{output}");
    let agent = stopped.agent.as_ref().expect("the agent's word");
    assert_eq!(agent.session, "abc-123");
    // Its environment stays off the disk, as for a running one.
    assert!(stopped.job.env.is_empty(), "{:?}", stopped.job.env);

    // Still there for the next Cellix, until it's resumed or closed.
    assert_eq!(hold::stopped(&folder).len(), 1);
    stopped.forget();
    assert!(hold::stopped(&folder).is_empty());
}

/// A dead host whose record can't be put aside yet keeps its socket and lock, so the next look
/// tries again: taken away, the notes left beside them were in neither list, and the agent was
/// never offered back (Codex's 68ef337a review, 9). Nor is any of it taken away when only a
/// part can't go (Codex's 0efc280e review, 8).
#[test]
fn a_dead_hosts_record_that_couldnt_be_put_aside_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = r#"printf '{"agent":"Claude Code","session":"abc-123"}' > "${CELLIX_HELD%.sock}.agent"; echo noted; sleep 60"#;
    let held = start(&folder, &job("Claude Code", script, dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "noted");
    let socket = held.socket.clone();
    drop(seen);
    drop(held);
    let host = cellix_agent::route::socket_peer(&socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process");
    let program = std::fs::read_to_string(socket.with_extension("pid")).unwrap();
    let program: i32 = program.trim().parse().unwrap();
    // The host, its socket's peer just now, while it holds the program; the program by the
    // number its host wrote, only while that number still runs this test's script, never
    // another's by then (codex-106 on 98f324ef). Each is kept with when it started and what
    // it runs, and signalled only while still that one.
    assert!(
        runs_script(program, "abc-123"),
        "the program's number isn't this test's script"
    );
    let program_kept = signal::Kept::new(program as u32, "abc-123");
    let host_kept = signal::Kept::new(host, env!("CARGO_BIN_EXE_cellix"));
    // Together, or the host, seeing its program end while `ps` answers, tidies up first.
    signal::Kept::signal_all(&[&program_kept, &host_kept], libc::SIGKILL);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::os::unix::net::UnixStream::connect(&socket).is_ok() || running(program) {
        assert!(Instant::now() < deadline, "the host should have died");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Where its record goes can't be used: nothing is put aside, nor taken away.
    let aside = folder.join("stopped");
    std::fs::write(&aside, "in the way").unwrap();
    assert!(hold::stopped(&folder).is_empty());
    assert!(
        socket.with_extension("json").is_file(),
        "its notes were taken away"
    );
    std::fs::remove_file(&aside).unwrap();

    // Only where its agent's word goes is in the way: nothing goes, nor is taken away, and
    // its notes are still beside the rest for the next look. Before, they went first, the
    // agent's word stayed, and the next look took it away as a dead host's with no notes
    // (Codex's 0efc280e review, 8).
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir(&aside).unwrap();
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let blocked = aside
        .join(socket.file_name().unwrap())
        .with_extension("agent");
    std::fs::create_dir_all(blocked.join("in the way")).unwrap();
    for _ in 0..2 {
        let listed = hold::stopped(&folder);
        assert!(
            listed.is_empty(),
            "it was offered with a part missing: {listed:?}"
        );
        assert!(
            socket.with_extension("json").is_file(),
            "its notes went without the rest"
        );
        assert!(
            socket.with_extension("agent").is_file(),
            "its agent's word was taken away"
        );
    }
    std::fs::remove_dir_all(&blocked).unwrap();
    let stopped = hold::stopped(&folder);
    assert_eq!(stopped.len(), 1, "it was never offered back: {stopped:?}");
    assert_eq!(
        stopped[0].agent.as_ref().map(|a| a.session.as_str()),
        Some("abc-123")
    );
    stopped[0].forget();
}

/// A move's word that its agent may still run here outlasts its host's own end: only Cellix
/// seeing that end settles it, and a host can't tell that its program went with it. The
/// record is listed as it stands, as moving and may still run here (Codex's 4c03eaff review,
/// 2).
#[test]
fn a_moves_mark_outlasts_its_hosts_end() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(
        &folder,
        &job("Job", "echo ready; read line; exit 0", dir.path()),
    );
    let (seen, over) = attach(&held);
    read_until(&seen, "ready");
    let socket = held.socket.clone();
    hold::keep_to_move(&socket, "Build box").unwrap();
    let mark = folder
        .join("stopped")
        .join(socket.file_name().unwrap())
        .with_extension("unsure");
    assert!(mark.is_file(), "its move wasn't marked");
    held.keys().unwrap().write_all(b"\n").unwrap();
    over.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(seen);
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while socket.exists() {
        assert!(Instant::now() < deadline, "its host never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(mark.is_file(), "its host's end took the mark");
    let stopped = hold::stopped(&folder);
    assert_eq!(stopped.len(), 1, "what resumes it went");
    assert_eq!(stopped[0].moving.as_deref(), Some("Build box"));
    assert!(stopped[0].unsure);
    stopped[0].forget();
}

/// A quit's mark goes as its own host's program ends, also where that had ended before the mark
/// was made; another launch's at that name, one that can't be read, and a move's, stay (#360).
#[test]
fn a_host_settles_the_record_of_its_own_quit_alone() {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::Permissions::from_mode;
    let dir = tempfile::tempdir().unwrap();
    for (case, goes) in [
        ("own", true),
        ("ended", true),
        ("another", false),
        ("unreadable", false),
        ("move", false),
    ] {
        let folder = dir.path().join(case);
        let script = "echo ready; read line; exit 0";
        let held = start(&folder, &job("Job", script, dir.path()));
        let socket = held.socket.clone();
        if case == "ended" {
            // Its host waits for its end to be seen: nobody listens here.
            held.keys().unwrap().write_all(b"\n").unwrap();
            let program = std::fs::read_to_string(socket.with_extension("pid")).unwrap();
            let program: i32 = program.trim().parse().unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while running(program) {
                assert!(Instant::now() < deadline, "SET-UP: it never ended");
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        let aside = folder.join("stopped");
        let mark = (aside.join(socket.file_name().unwrap())).with_extension("unsure");
        match case {
            "move" => hold::keep_to_move(&socket, "Build box").unwrap(),
            "another" | "unreadable" => {
                std::fs::create_dir(&aside).unwrap();
                std::fs::set_permissions(&aside, mode(0o700)).unwrap();
                std::fs::write(&mark, "quit another").unwrap();
                if case == "unreadable" {
                    std::fs::set_permissions(&mark, mode(0o000)).unwrap();
                }
            }
            _ => held.keep_to_quit().unwrap(),
        }
        assert!(mark.is_file(), "{case}: not marked");
        held.kill();
        let deadline = Instant::now() + Duration::from_secs(10);
        while socket.exists() {
            assert!(Instant::now() < deadline, "{case}: its host never went");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(!mark.exists(), goes, "{case}");
        if matches!(case, "own" | "ended" | "move") {
            let stopped = hold::stopped(&folder);
            assert_eq!(stopped.len(), 1, "{case}: what resumes it went");
            assert_eq!(stopped[0].unsure, !goes, "{case}");
            stopped[0].forget();
        }
    }
}

/// Every file of `folder` and what's in it.
fn files_in(folder: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<_> = (entries.map(|entry| entry.path()))
        .map(|path| (path.clone(), std::fs::read(&path).unwrap()))
        .collect();
    found.sort();
    found
}

/// A quit keeps only its own notes, and writes over no record that's aside at that name but its
/// own launch's: refused, everything stays as it was (codex-review on #360, 2).
#[test]
fn a_quit_keeps_no_other_launchs_record_and_writes_over_none() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Job", "echo ready; sleep 60", dir.path()));
    let (notes, aside) = (held.socket.with_extension("json"), folder.join("stopped"));
    let own = std::fs::read(&notes).unwrap();
    // The notes beside its socket are another host's by now.
    let mut said: serde_json::Value = serde_json::from_slice(&own).unwrap();
    said["id"] = "another".into();
    let anothers = serde_json::to_vec(&said).unwrap();
    std::fs::write(&notes, &anothers).unwrap();
    assert!(held.keep_to_quit().is_err(), "kept another's notes");
    assert_eq!(std::fs::read(&notes).unwrap(), anothers);
    assert_eq!(files_in(&aside), [], "something was put aside");
    std::fs::write(&notes, &own).unwrap();
    // Another launch's record is aside at that name.
    let _ = std::fs::create_dir(&aside);
    std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o700)).unwrap();
    let kept = aside.join(held.socket.file_name().unwrap());
    for (extension, said) in [
        ("json", anothers.as_slice()),
        ("agent", b"its word"),
        ("log", b"its output"),
        ("unsure", b"quit another"),
    ] {
        std::fs::write(kept.with_extension(extension), said).unwrap();
    }
    let before = files_in(&aside);
    assert!(held.keep_to_quit().is_err(), "wrote over another's record");
    assert_eq!(files_in(&aside), before);
    assert_eq!(std::fs::read(&notes).unwrap(), own, "its own were taken");
    for (path, _) in before {
        std::fs::remove_file(path).unwrap();
    }
    // Its own, kept again: the record stays, with the newer word of what resumes it.
    held.keep_to_quit().unwrap();
    std::fs::write(&notes, &own).unwrap();
    std::fs::write(held.socket.with_extension("agent"), "a newer word").unwrap();
    held.keep_to_quit().unwrap();
    assert_eq!(std::fs::read(kept.with_extension("json")).unwrap(), own);
    let word = std::fs::read(kept.with_extension("agent")).unwrap();
    assert_eq!(word, b"a newer word");
    held.kill();
}

/// A name any part of a stopped record still has isn't given out again: a quit couldn't keep an
/// agent of that name, and left it running (codex-review on #360, 2).
#[test]
fn a_name_a_stopped_record_has_is_passed_over() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for part in [
        "json", "log", "agent", "pid", "quit", "claimed", "moving", "unsure", "making",
    ] {
        let folder = dir.path().join(part);
        let aside = folder.join("stopped");
        std::fs::create_dir_all(&aside).unwrap();
        for at in [&folder, &aside] {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let left = aside.join("1-1").with_extension(part);
        std::fs::write(&left, "its record").unwrap();
        // Another's whose name only begins the same takes none.
        std::fs::write(aside.join("2-22.json"), "another's").unwrap();
        let names = ["1-1".to_string(), "2-2".to_string()];
        let program = Path::new(env!("CARGO_BIN_EXE_cellix"));
        let job = job("Job", "echo ready; sleep 60", dir.path());
        let held = hold::start_named(program, &folder, &job, names).unwrap();
        assert_eq!(held.socket, folder.join("2-2.sock"), "{part}");
        assert_eq!(std::fs::read(&left).unwrap(), b"its record", "{part}");
        held.kill();
    }
}

/// A record kept to resume that can't be read now is left as it is, never taken away as
/// though it said nothing, and is counted as unread for the window to say (Codex's d5cca529
/// review, 3).
#[test]
fn a_stopped_record_that_cant_be_read_is_left_as_it_is() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let aside = folder.join("stopped");
    std::fs::create_dir_all(&aside).unwrap();
    for at in [&folder, &aside] {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let record = aside.join("1-1.json");
    std::fs::write(&record, "{}").unwrap();
    std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(hold::stopped(&folder).is_empty());
    assert!(record.exists(), "taken away though it couldn't be read");
    assert_eq!(hold::unread_stopped(&folder), 1);
    std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(hold::unread_stopped(&folder), 0);
}

#[test]
fn a_program_that_finishes_leaves_nothing_to_resume() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Job", "echo finished; exit 0", dir.path()));
    let (seen, over) = attach(&held);
    read_until(&seen, "finished");
    over.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .any(|e| e.path().is_file())
    {
        assert!(Instant::now() < deadline, "the host should have cleared up");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(hold::stopped(&folder).is_empty());
}

#[test]
fn two_cellix_windows_share_a_program_and_whoever_types_sets_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = r#"echo ready; while read line; do echo "got $line at $(stty size)"; done"#;
    let held = start(&folder, &job("Shared", script, dir.path()));
    let (first, _) = attach(&held);
    read_until(&first, "ready");
    held.resize((100, 30), (1000, 600));

    // A second window, as on another machine: it sees what was shown, and what comes after.
    let other = Held::connect(&held.socket).unwrap();
    let (second, _) = attach(&other);
    read_until(&second, "ready");
    other.resize((80, 24), (800, 480));

    // Typing in the first keeps its size; the second watching changes nothing.
    held.keys().unwrap().write_all(b"one\n").unwrap();
    read_until(&first, "got one at 30 100");
    read_until(&second, "got one at 30 100");

    // Typing in the second gives the program its size.
    other.keys().unwrap().write_all(b"two\n").unwrap();
    read_until(&second, "got two at 24 80");
    read_until(&first, "got two at 24 80");

    // One leaving leaves the other with it.
    drop(second);
    drop(other);
    held.keys().unwrap().write_all(b"three\n").unwrap();
    read_until(&first, "got three at 30 100");
    held.kill();
}

/// Ends the host as the test does, passed or failed.
struct Ends<F: Fn()>(F);

impl<F: Fn()> Drop for Ends<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Prints its size each time it's told of a new one, and reads nothing.
const SAYS_SIZE: &str = "trap 'stty size' WINCH; echo ready; while :; do sleep 1 & wait; done";

/// The folder's broker connects to each host twice a second only to see whether it answers, and
/// says nothing of a size. A window's new size that came while such a connection stood was kept
/// and never given to the program, until the person typed in it (GitHub's 0.40.1 run).
#[test]
fn a_connection_that_asks_for_no_size_keeps_none_from_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Zoomed", SAYS_SIZE, dir.path()));
    let _ends = Ends(held.stopper());
    let (seen, _) = attach(&held);
    read_until(&seen, "ready");
    held.resize((100, 30), (1000, 600));
    read_until(&seen, "30 100");

    // Counted by the host once it has been sent what's kept.
    let look = Held::connect(&held.socket).unwrap();
    let (looked, _) = attach(&look);
    read_until(&looked, "30 100");
    held.resize((90, 20), (900, 400));
    read_until(&seen, "20 90");
}

/// Two windows of different sizes: whoever types sizes the program, and once one has gone the
/// other's size is the program's, with nobody typing.
#[test]
fn a_window_left_alone_with_a_program_gives_it_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Left", SAYS_SIZE, dir.path()));
    let _ends = Ends(held.stopper());
    let (seen, _) = attach(&held);
    read_until(&seen, "ready");
    held.resize((100, 30), (1000, 600));
    read_until(&seen, "30 100");

    let other = Held::connect(&held.socket).unwrap();
    let (second, _) = attach(&other);
    read_until(&second, "30 100");
    other.resize((80, 24), (800, 480));
    // Its size gets there before it types, and is the program's once it does.
    other.keys().unwrap().write_all(b"x").unwrap();
    read_until(&seen, "24 80");
    other.leave();
    read_until(&seen, "30 100");
}

/// `cellix attach` running, its terminal and what it shows.
type Attached = (
    Box<dyn portable_pty::Child + Send + Sync>,
    Box<dyn portable_pty::MasterPty + Send>,
    Receiver<Vec<u8>>,
);

/// `cellix attach` on `socket` in a terminal of `cols` by `rows`.
fn attached(socket: &Path, (cols, rows): (u16, u16)) -> Attached {
    let pty = portable_pty::native_pty_system()
        .openpty(cells(cols, rows))
        .unwrap();
    let mut command = portable_pty::CommandBuilder::new(env!("CARGO_BIN_EXE_cellix"));
    command.arg("attach");
    command.arg(socket);
    let child = pty.slave.spawn_command(command).unwrap();
    let mut reader = pty.master.try_clone_reader().unwrap();
    let (output, seen) = channel();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(read) = std::io::Read::read(&mut reader, &mut buffer) {
            if read == 0 || output.send(buffer[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    (child, pty.master, seen)
}

fn cells(cols: u16, rows: u16) -> portable_pty::PtySize {
    portable_pty::PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// `cellix attach`, which a tab on another machine runs over SSH, gives the program its
/// terminal's size as it changes, with nobody typing, and typing keeps it.
#[test]
fn an_attached_terminals_new_size_reaches_the_program_and_typing_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = r#"exec python3 -I -c "
import os, signal, sys
def size():
    cols, rows = os.get_terminal_size(0)
    return f'{rows} {cols}'
signal.signal(signal.SIGWINCH, lambda *_: print('now', size(), flush=True))
print('ready', flush=True)
for line in sys.stdin:
    print('got', line.strip(), 'at', size(), flush=True)
""#;
    let held = start(&folder, &job("Attached", script, dir.path()));
    let _ends = Ends(held.stopper());
    let (ready, _) = attach(&held);
    read_until(&ready, "ready");

    let (mut child, terminal, seen) = attached(&held.socket, (100, 30));
    read_until(&seen, "now 30 100");
    terminal.resize(cells(90, 20)).unwrap();
    read_until(&seen, "now 20 90");
    let mut keys = terminal.take_writer().unwrap();
    keys.write_all(b"one\n").unwrap();
    read_until(&seen, "got one at 20 90");

    // `attach` ends as the program does.
    held.kill();
    child.wait().unwrap();
}

/// A window whose size the program had, and which only watches from then on, leaves the other's.
#[test]
fn a_window_that_turns_to_watching_leaves_the_program_the_others_size() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Watching", SAYS_SIZE, dir.path()));
    let _ends = Ends(held.stopper());
    let (seen, _) = attach(&held);
    read_until(&seen, "ready");
    held.resize((100, 30), (1000, 600));
    read_until(&seen, "30 100");

    let other = Held::connect(&held.socket).unwrap();
    other.resize((80, 24), (800, 480));
    other.keys().unwrap().write_all(b"x").unwrap();
    read_until(&seen, "24 80");
    other.watch().unwrap();
    read_until(&seen, "30 100");
}

/// So does one that ends with no word, as a killed Cellix does.
#[test]
fn a_window_that_is_killed_leaves_the_program_the_others_size() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Killed", SAYS_SIZE, dir.path()));
    let _ends = Ends(held.stopper());
    let (seen, _) = attach(&held);
    read_until(&seen, "ready");
    held.resize((100, 30), (1000, 600));
    read_until(&seen, "30 100");

    let (mut child, terminal, shown) = attached(&held.socket, (80, 24));
    read_until(&shown, "30 100");
    // The size it asks for goes before what it types.
    let mut keys = terminal.take_writer().unwrap();
    keys.write_all(b"x").unwrap();
    read_until(&seen, "24 80");
    let pid = child.process_id().unwrap() as i32;
    // SAFETY: the test's own child, not yet waited for.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    read_until(&seen, "30 100");
    child.wait().unwrap();
}

/// A program that asked to hear of focus (DECSET 1004), as Claude Code does as it starts, is
/// still known to have asked by a Cellix that joins after the asking has gone from what the
/// host keeps: it's asked again ahead of what's kept, so that Cellix tells the program where the
/// keyboard is. What Cellix tells it reaches it as keys do.
#[test]
fn a_cellix_joining_later_knows_the_program_asked_to_hear_of_focus() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let (printed, heard) = (dir.path().join("printed"), dir.path().join("heard"));
    // It asks, then prints more than the host keeps, then writes down all it's sent.
    let script = format!(
        "stty raw -echo; printf '\\033[?1004hasked'; head -c 5000000 /dev/zero; printf done; \
         touch '{}'; cat > '{}'",
        printed.display(),
        heard.display()
    );
    let held = start(&folder, &job("Agent", &script, dir.path()));
    let socket = held.socket.clone();
    // Nobody watches while it prints.
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !printed.exists() {
        assert!(Instant::now() < deadline, "it never finished printing");
        std::thread::sleep(Duration::from_millis(20));
    }

    let again = Held::connect(&socket).unwrap();
    let (seen, _) = attach(&again);
    let first = seen.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(first, b"\x1b[?1004h", "asked again, first");
    let mut kept = Vec::new();
    while !kept.ends_with(b"done") {
        assert!(Instant::now() < deadline, "the rest never came");
        if let Ok(bytes) = seen.recv_timeout(Duration::from_millis(100)) {
            kept.extend(bytes);
        }
    }
    let has = |text: &[u8], wanted: &[u8]| text.windows(wanted.len()).any(|w| w == wanted);
    assert!(
        !has(&kept, b"asked") && !has(&kept, b"1004"),
        "what's kept no longer holds its asking"
    );

    // What Cellix tells it goes to it whole, as keys do.
    again.keys().unwrap().write_all(b"\x1b[O").unwrap();
    while std::fs::read(&heard).unwrap_or_default() != b"\x1b[O" {
        assert!(Instant::now() < deadline, "it never heard it");
        std::thread::sleep(Duration::from_millis(20));
    }
    again.kill();
}

/// A program on the alternate screen with the mouse its own, as Codex is, is still shown
/// that way by a Cellix that joins after it set those modes has gone from what the host keeps,
/// as after an SSH link dropped in a long session: they're set again ahead of what's kept.
/// From the user: "Codex sessions scroll doesn't work after resuming", the wheel scrolling the
/// pane's own empty history instead of reaching Codex. A mode set and taken back before isn't.
#[test]
fn a_cellix_joining_later_shows_the_program_on_its_screen_with_its_mouse() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let printed = dir.path().join("printed");
    let script = format!(
        "stty raw -echo; printf '\\033[?2004h\\033[?1049h\\033[?1000h\\033[?1006h\\033[?1004h'; \
         printf '\\033[?1004l'; head -c 5000000 /dev/zero; printf done; touch '{}'; sleep 60",
        printed.display(),
    );
    let held = start(&folder, &job("Codex", &script, dir.path()));
    let socket = held.socket.clone();
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !printed.exists() {
        assert!(Instant::now() < deadline, "it never finished printing");
        std::thread::sleep(Duration::from_millis(20));
    }
    let again = Held::connect(&socket).unwrap();
    let (seen, _) = attach(&again);
    let first = seen.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&first),
        "\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004h",
        "the alternate screen, then the mouse and paste, and not focus, taken back"
    );
    let mut kept = Vec::new();
    while !kept.ends_with(b"done") {
        assert!(Instant::now() < deadline, "the rest never came");
        if let Ok(bytes) = seen.recv_timeout(Duration::from_millis(100)) {
            kept.extend(bytes);
        }
    }
    let has = |text: &[u8], wanted: &[u8]| text.windows(wanted.len()).any(|w| w == wanted);
    assert!(!has(&kept, b"\x1b[?1049h"), "what's kept no longer sets it");
    again.kill();
}

/// A shell's host says which program is in front of the shell, by its name, as that changes,
/// and nothing once the shell is back at its prompt. An interactive shell gives each command a
/// process group of its own, as a person's does.
#[test]
fn the_host_names_the_program_in_front_of_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let mut shell = job("Terminal", "", dir.path());
    shell.argv = vec!["sh".to_string(), "-i".to_string()];
    shell
        .env
        .extend(["PS1=ready$ ".to_string(), "ENV=".to_string()]);
    let held = start(&folder, &shell);
    let (seen, over) = attach(&held);
    read_until(&seen, "ready$");
    assert_eq!(held.foreground(), "", "the shell itself is in front");
    held.keys()
        .unwrap()
        .write_all(b"sleep 2; echo slept\n")
        .unwrap();
    let until = |wanted: &str, held: &Held| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while held.foreground() != wanted {
            assert!(
                Instant::now() < deadline,
                "never {wanted:?}: {:?}",
                held.foreground()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    until("sleep", &held);
    read_until(&seen, "slept");
    until("", &held);
    // A Cellix that joins later is told what's in front as it joins.
    held.keys().unwrap().write_all(b"sleep 3\n").unwrap();
    until("sleep", &held);
    let again = Held::connect(&held.socket).unwrap();
    let _kept = attach(&again);
    until("sleep", &again);
    // Stopped, as nothing ends it by itself.
    held.kill();
    over.recv_timeout(Duration::from_secs(10))
        .expect("the host never ended once stopped");
}

/// A session stopped on purpose, as closing its workspace or quitting stops it, with nobody left
/// to hear it end. Its host waited to tell a viewer the program had exited, and none came: it
/// kept its socket, the next Cellix counted it as still running, and the workspace closed from
/// its tile opened again (the user's report of 25 Nov). Asked to stop, the host lets go once the
/// program ends, and leaves nothing to resume.
#[test]
fn a_program_stopped_with_nobody_left_to_hear_it_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Shell", "echo up; sleep 60", dir.path()));
    // Nobody listening, as when Cellix quits: it asks for the stop and is gone a moment
    // later. A viewer still attached would hear the program end and let the host go anyway.
    wait_running(&folder);
    held.kill();
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .any(|e| e.path().is_file())
    {
        assert!(
            Instant::now() < deadline,
            "the host should have let go: {:?}",
            std::fs::read_dir(&folder)
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(hold::left_running(&folder).is_empty());
    assert!(hold::stopped(&folder).is_empty());
}

/// A program that doesn't end on a hang-up is still ended when it's stopped on purpose.
#[test]
fn a_program_that_ignores_the_hang_up_is_still_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = "trap '' HUP; echo up; while :; do sleep 1; done";
    let held = start(&folder, &job("Stubborn", script, dir.path()));
    wait_running(&folder);
    // Long enough for the shell to have set its trap.
    std::thread::sleep(Duration::from_millis(300));
    held.kill();
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(15);
    while std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .any(|e| e.path().is_file())
    {
        assert!(Instant::now() < deadline, "the host should have ended it");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(hold::left_running(&folder).is_empty());
}

/// A new Cellix opens a folder that was an open workspace or has something running in it, and
/// leaves one where something only stopped: that is offered to resume, not opened. A workspace
/// closed from its tile with a session that had stopped in it came back every time.
#[test]
fn only_an_open_workspace_or_running_work_opens_again_by_itself() {
    let named = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let open = hold::Activity {
        open: true,
        ..Default::default()
    };
    let running = hold::Activity {
        running: named(&["Claude Code"]),
        ..Default::default()
    };
    let stopped = hold::Activity {
        stopped: named(&["Terminal"]),
        ..Default::default()
    };
    assert!(open.reopens() && running.reopens());
    assert!(
        !stopped.reopens(),
        "a folder closed on purpose stays closed"
    );
    assert!(!stopped.is_empty(), "and is still offered to resume");
}

/// A workspace's broker watches each agent's host to type messages in and read what it says,
/// beside the Cellix the person looks at. It only watches: the size it asks for is never the
/// program's, it's told the program's size instead, what it types goes in, and its hearing the
/// program end doesn't let the host go before the person's Cellix has heard it too.
#[test]
fn a_watcher_neither_sizes_the_program_nor_counts_as_seeing_it_end() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = r#"echo ready; while read line; do echo "got $line at $(stty size)"; [ "$line" = end ] && exit 0; done"#;
    let held = start(&folder, &job("Watched", script, dir.path()));
    let (person, _) = attach(&held);
    read_until(&person, "ready");
    held.resize((100, 30), (1000, 600));

    let broker = Held::connect(&held.socket).unwrap();
    let (watched, over) = attach(&broker);
    broker.watch().unwrap();
    read_until(&watched, "ready");
    // Told the program's size, and its own asked for changes nothing, even as it types.
    let deadline = Instant::now() + Duration::from_secs(5);
    while broker.program_size() != Some([100, 30, 1000, 600]) {
        assert!(Instant::now() < deadline, "{:?}", broker.program_size());
        std::thread::sleep(Duration::from_millis(20));
    }
    broker.resize((40, 10), (400, 200));
    broker.keys().unwrap().write_all(b"one\n").unwrap();
    read_until(&watched, "got one at 30 100");
    read_until(&person, "got one at 30 100");
    // The person's size still goes in, and the watcher hears of it.
    held.resize((90, 20), (900, 400));
    held.keys().unwrap().write_all(b"two\n").unwrap();
    read_until(&watched, "got two at 20 90");
    let deadline = Instant::now() + Duration::from_secs(5);
    while broker.program_size() != Some([90, 20, 900, 400]) {
        assert!(Instant::now() < deadline, "{:?}", broker.program_size());
        std::thread::sleep(Duration::from_millis(20));
    }

    // The person's Cellix goes, as when a connection drops, and the program ends with only
    // the watcher there: it hears the end, but the host stays for the person to see it.
    // A dropped receiver only closes its connection when the next output reaches it, so the
    // watcher types a line first and hears it back. The next line is
    // the program's last, with no pause before it exits.
    drop(person);
    drop(held);
    broker.keys().unwrap().write_all(b"ping\n").unwrap();
    read_until(&watched, "got ping");
    broker.keys().unwrap().write_all(b"end\n").unwrap();
    read_until(&watched, "got end");
    over.recv_timeout(Duration::from_secs(5)).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        hold::left_running(&folder).len(),
        1,
        "the host stays for the person"
    );

    // The person's next Cellix joins, hears it ended, and then the host goes.
    let socket = hold::left_running(&folder)[0].1.clone();
    let again = Held::connect(&socket).unwrap();
    let (seen, ended) = attach(&again);
    read_until(&seen, "got end");
    ended.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !hold::left_running(&folder).is_empty() {
        assert!(Instant::now() < deadline, "the host should have gone");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The launchd job a process runs in, by the resource coalition launchd keeps for each job:
/// every process an app starts stays in the app's, setsid or not. Asked of launchd, which
/// tells the person of their own processes without root.
#[cfg(target_os = "macos")]
fn launchd_job_of(pid: i32) -> String {
    let printed = std::process::Command::new("/bin/launchctl")
        .args(["print", &format!("pid/{pid}")])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&printed.stdout);
    let block = text
        .split("resource coalition = {")
        .nth(1)
        .unwrap_or_else(|| panic!("no coalition for {pid}: {text}"));
    let name = block
        .lines()
        .find_map(|line| line.trim().strip_prefix("name = "))
        .unwrap_or_else(|| panic!("no coalition name for {pid}: {text}"));
    name.trim().to_string()
}

#[cfg(target_os = "macos")]
fn job_loaded(label: &str) -> bool {
    std::process::Command::new("/bin/launchctl")
        .args(["list", label])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// A terminal's quit takes every process in the terminal's launchd job with it, setsid or
/// not, so a held program runs in a launchd job of Cellix's own, not the job of whatever
/// started Cellix: here the test, standing in for the terminal. Stopping it takes the job
/// away, so none is left behind. With `CELLIX_APART=session`, as before, the program shares
/// the test's job.
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "launchd jobs are macOS's")]
fn a_held_program_runs_in_a_launchd_job_of_its_own_and_stopping_takes_it_away() {
    #[cfg(target_os = "macos")]
    a_held_program_runs_in_a_launchd_job_of_its_own_and_stopping_takes_it_away_on_macos();
}

#[cfg(target_os = "macos")]
fn a_held_program_runs_in_a_launchd_job_of_its_own_and_stopping_takes_it_away_on_macos() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Own", "echo up; sleep 600", dir.path()));
    let (seen, over) = attach(&held);
    read_until(&seen, "up");
    let pid = std::fs::read_to_string(held.socket.with_extension("pid")).unwrap();
    let pid: i32 = pid.trim().parse().unwrap();
    let ours = launchd_job_of(std::process::id() as i32);
    let theirs = launchd_job_of(pid);
    assert_ne!(
        theirs, ours,
        "the program shares the job of what started it"
    );
    assert!(
        theirs.starts_with("dev.cellix.apart.host."),
        "the program is in {theirs}"
    );
    assert!(job_loaded(&theirs));
    // The property list it was made from lived only while launchd read it.
    let lists = hold::sessions_base().join("launchd");
    assert!(!lists.join(format!("{theirs}.plist")).exists());

    held.kill();
    over.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while job_loaded(&theirs) {
        assert!(Instant::now() < deadline, "{theirs} was left loaded");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A broker which starts after the program ended also gets a replay. The
/// host used to count a successful write into the socket as somebody
/// seeing the end, before it could even read WATCH on that socket.
#[test]
fn a_late_watcher_and_a_socket_probe_cannot_consume_the_final_line() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let script = "echo ready; read line; printf 'last %s' \"$line\"";
    let first = start(&folder, &job("Watched", script, dir.path()));
    first.watch().unwrap();
    let (output, ended) = attach(&first);
    read_until(&output, "ready");
    first.keys().unwrap().write_all(b"message\n").unwrap();
    ended.recv_timeout(Duration::from_secs(5)).unwrap();
    read_until(&output, "last message");

    // A liveness probe can be descheduled between connect and close.
    // Leave it open until the host has handled the next connection.
    let probe = std::os::unix::net::UnixStream::connect(&first.socket).unwrap();
    let broker = Held::connect(&first.socket).unwrap();
    broker.watch().unwrap();
    let (watched, over) = attach(&broker);
    over.recv_timeout(Duration::from_secs(5)).unwrap();
    read_until(&watched, "last message");
    drop(probe);

    let person = Held::connect(&first.socket).unwrap();
    let (seen, end) = attach(&person);
    end.recv_timeout(Duration::from_secs(5)).unwrap();
    read_until(&seen, "last message");
    let deadline = Instant::now() + Duration::from_secs(5);
    while first.socket.exists() {
        assert!(Instant::now() < deadline, "the viewer saw the end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A program that runs `body` as a shell script, in `dir`.
fn script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    crate::test_program::write_program(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    path
}

/// A host that takes a while to start, as one does on its first run after an update or on a
/// busy machine, is waited for while it runs, past the 5 s it once had (#116). One that ends
/// as it starts fails at once, saying so, and not that its socket is missing.
#[test]
fn a_slow_host_is_waited_for_and_one_that_ends_as_it_starts_fails_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let cellix = env!("CARGO_BIN_EXE_cellix");
    let slow = script(
        dir.path(),
        "slow",
        &format!("sleep 7\nexec '{cellix}' \"$@\""),
    );
    let began = Instant::now();
    let held = hold::start(
        &slow,
        &dir.path().join("held"),
        &job("Slow", "echo up; sleep 30", dir.path()),
    )
    .unwrap();
    assert!(
        began.elapsed() >= Duration::from_secs(7),
        "the start was slowed"
    );
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
    held.kill();

    let ends = script(dir.path(), "ends", "exit 1");
    let began = Instant::now();
    let failed = hold::start(
        &ends,
        &dir.path().join("other"),
        &job("Ends", "echo up", dir.path()),
    )
    .err()
    .expect("a host that ends doesn't start");
    // Well short of the minute one that runs is given.
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
    assert!(
        failed.to_string().contains("ended as it started"),
        "{failed}"
    );
}

/// A shell whose startup file is `rc`, as a Terminal is started, in `project`.
fn shell_with(project: &Path, rc: &Path) -> Job {
    Job {
        name: "Terminal".to_string(),
        argv: vec!["/bin/sh".to_string(), "-i".to_string()],
        env: vec![format!("ENV={}", rc.display())],
        folder: project.to_path_buf(),
        size: (80, 24),
        pixels: (0, 0),
        member: None,
    }
}

/// A prompt that marks itself as shell integration does (OSC 133 A).
const MARKED: &str = "PS1=\"$(printf '\\033]133;A\\007')$ \"\n";

/// Types `line` into `held`, and reads until `wanted`: what it read, which may hold more.
fn run_in(held: &Held, seen: &Receiver<Vec<u8>>, line: &str, wanted: &str) -> String {
    held.keys()
        .unwrap()
        .write_all(format!("{line}\n").as_bytes())
        .unwrap();
    read_until(seen, wanted)
}

/// Ends what a test was given once dropped, the test done or failed: Cellix ends none of them by
/// itself, and they'd run on after the test's folder went. Each host is told to stop through the
/// connection the test was given, which reaches it whatever has become of its socket since, as
/// when the test is of that and failing (noend fixes' review, 5), and only it: nothing else at
/// its path, or in its folder, is touched (noend 259c30a9 review, 3), and nothing is reached by
/// its path to be registered, as what's there by then may be another's (noend final review, 6).
/// A connection of its own is kept too, where the host it was given answers at its path, saying
/// the token it was started with, within a bound: it only watches, and reads all it's sent, so
/// the host neither lets it go for output left unread nor counts it as one looking at the
/// program (review, 5).
struct EndHeld {
    hosts: Vec<Kept>,
}

/// A host a test was given: how to tell it to stop, its process, and a connection of its own.
struct Kept {
    stop: Box<dyn Fn() + Send>,
    host: i32,
    control: Option<(Held, Receiver<()>)>,
}

/// Takes what a host sends, and keeps none of it.
struct Unread;

impl hold::Sink for Unread {
    fn put(&self, _bytes: Vec<u8>) -> bool {
        true
    }
}

impl EndHeld {
    fn new() -> Self {
        Self { hosts: Vec::new() }
    }

    /// Keeps what ends `held`'s host.
    fn hold(&mut self, held: &Held) {
        let host = held.peer_pid().expect("the host's process") as i32;
        let control = Held::connect_as(&held.socket, held.id())
            .ok()
            .and_then(|control| {
                control.watch().ok()?;
                let (gone, over) = channel();
                control
                    .listen(Unread, move || {
                        let _ = gone.send(());
                    })
                    .ok()?;
                Some((control, over))
            });
        self.hosts.push(Kept {
            stop: Box::new(held.stopper()),
            host,
            control,
        });
    }
}

impl Drop for EndHeld {
    fn drop(&mut self) {
        for kept in &self.hosts {
            (kept.stop)();
            if let Some((control, _)) = &kept.control {
                control.kill();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        for kept in &self.hosts {
            // Its connection ends as it does.
            if let Some((_, over)) = &kept.control {
                let _ = over.recv_timeout(deadline.saturating_duration_since(Instant::now()));
            }
            while running(kept.host) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// A test's teardown ends a host it was given though its socket has gone and the test is
/// failing: it keeps a connection of its own (noend fixes' review, 5).
#[test]
fn a_tests_teardown_ends_a_host_whose_socket_went() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Left", "echo up; sleep 600", dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
    let host = cellix_agent::route::socket_peer(&held.socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process") as i32;
    let mut end = EndHeld::new();
    end.hold(&held);
    std::fs::remove_file(&held.socket).unwrap();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _end = end;
        panic!("the test under the teardown failed");
    }));
    assert!(unwound.is_err());
    assert!(!running(host), "the host outlived the teardown");
}

/// A test's teardown ends only the hosts it holds connections to: it sent the word to stop to
/// whatever was at their sockets' paths by then, and to anything a link in their folder led to,
/// opening up its permissions first (noend 259c30a9 review, 3).
#[test]
fn a_tests_teardown_leaves_another_at_its_hosts_path_alone() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Mine", "echo up; sleep 600", dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
    let host = cellix_agent::route::socket_peer(&held.socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process") as i32;
    let mut end = EndHeld::new();
    end.hold(&held);
    // Another bound at its path since, and another reached through a link beside it.
    std::fs::remove_file(&held.socket).unwrap();
    let other = UnixListener::bind(&held.socket).unwrap();
    other.set_nonblocking(true).unwrap();
    chmod(&held.socket, 0o600);
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let linked = UnixListener::bind(elsewhere.join("9-9.sock")).unwrap();
    linked.set_nonblocking(true).unwrap();
    chmod(&elsewhere.join("9-9.sock"), 0o600);
    std::os::unix::fs::symlink(elsewhere.join("9-9.sock"), folder.join("9-9.sock")).unwrap();
    drop(end);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for (listener, path) in [
        (&other, held.socket.clone()),
        (&linked, elsewhere.join("9-9.sock")),
    ] {
        assert!(
            listener
                .accept()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock),
            "the teardown reached {}",
            path.display()
        );
        assert_eq!(
            mode(&path),
            0o600,
            "the teardown opened up {}",
            path.display()
        );
    }
    assert!(!running(host), "the host outlived the teardown");
}

/// A test's teardown ends its host though the test read nothing of a program that wrote far
/// more than a viewer may leave unread: the connection it keeps only watches, and reads all it's
/// sent, so the host never lets it go (noend 259c30a9 review, 5).
#[test]
fn a_tests_teardown_outlasts_output_nobody_reads() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(
        &folder,
        &job(
            "Loud",
            "head -c 24000000 /dev/zero | tr '\\0' x; echo; echo loud-done; exec sleep 600",
            dir.path(),
        ),
    );
    let host = cellix_agent::route::socket_peer(&held.socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process") as i32;
    let mut end = EndHeld::new();
    end.hold(&held);
    // Long past the time a viewer that reads nothing is given, the output written by then.
    std::thread::sleep(Duration::from_secs(8));
    std::fs::remove_file(&held.socket).unwrap();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _end = end;
        panic!("the test under the teardown failed");
    }));
    assert!(unwound.is_err());
    assert!(!running(host), "the host outlived the teardown");
}

/// A host that fails before it answers leaves its name, notes and lock to the start that made
/// them: it took them away as it failed, so the name was free while its caller still looked
/// there, and that start reached another's host there, or took another's reservation away
/// (noend 259c30a9 review, 1).
#[test]
fn a_host_that_fails_before_answering_leaves_its_name_to_its_caller() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    let socket = folder.join("1-2.sock");
    let absent = Job {
        argv: vec![dir.path().join("absent").display().to_string()],
        ..job("Absent", "", dir.path())
    };
    std::fs::write(
        socket.with_extension("json"),
        serde_json::to_vec(&absent).unwrap(),
    )
    .unwrap();
    // As a start makes it, before the host takes it.
    std::fs::write(socket.with_extension("lock"), "").unwrap();
    let status = host_at(&socket);
    assert!(!status.success(), "a host with no program to start served");
    assert!(
        std::fs::symlink_metadata(&socket).is_err(),
        "its socket was left where nobody answers"
    );
    assert!(
        socket.with_extension("json").exists(),
        "its notes were taken from its caller"
    );
    assert!(
        socket.with_extension("lock").exists(),
        "its name was let go before its caller had seen it fail"
    );
}

/// A host does all that can fail before it starts the program: one that couldn't put its notes
/// right once the program was running left it running with nobody to reach it, and its caller
/// free to start it again (noend 259c30a9 review, 2).
#[test]
fn a_host_that_cant_write_its_notes_never_starts_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    let socket = folder.join("1-2.sock");
    let ran = dir.path().join("ran");
    let marked = job(
        "Marked",
        &format!(
            "trap '' HUP; echo ran > '{}'; exec sleep 600",
            ran.display()
        ),
        dir.path(),
    );
    let notes = socket.with_extension("json");
    std::fs::write(&notes, serde_json::to_vec(&marked).unwrap()).unwrap();
    chmod(&notes, 0o400);
    std::fs::write(socket.with_extension("lock"), "").unwrap();
    let status = host_at(&socket);
    assert!(
        !status.success(),
        "a host that couldn't write its notes served"
    );
    std::thread::sleep(Duration::from_secs(2));
    assert!(!ran.exists(), "the program was started");
}

/// A start whose host fails once its program has started ends the program, and says it ran:
/// it's never started again in its place, as Cellix's own fallback would have. A directory where
/// the program's pid goes is such a failure: the start answered with no pid to read (noend
/// 259c30a9 review, 2).
#[test]
fn a_start_whose_program_ran_ends_it_and_says_so_when_its_host_fails() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    std::fs::create_dir(folder.join("n.pid")).unwrap();
    let ran = dir.path().join("ran");
    let failed = match hold::start_named(
        Path::new(env!("CARGO_BIN_EXE_cellix")),
        &folder,
        &job(
            "Ran",
            &format!(
                "trap '' HUP; sleep 1; echo ran > '{}'; exec sleep 600",
                ran.display()
            ),
            dir.path(),
        ),
        ["n".to_string()],
    ) {
        Ok(held) => {
            held.kill();
            panic!("a host that couldn't say its program's pid started");
        }
        Err(e) => e,
    };
    assert!(hold::launched(&failed), "{failed}");
    std::thread::sleep(Duration::from_secs(3));
    assert!(!ran.exists(), "the program ran on after its host failed");
    for extension in ["sock", "json", "lock"] {
        let path = folder.join(format!("n.{extension}"));
        assert!(
            std::fs::symlink_metadata(&path).is_err(),
            "{} was left",
            path.display()
        );
    }
}

/// A look at what runs answers though a socket's queue is full: a connect to one waits for good
/// on Linux, and held up a test's teardown, which looks before it ends what it finds (noend
/// 259c30a9 review, 4).
#[test]
fn a_look_at_what_runs_never_waits_on_a_full_queue() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    let socket = folder.join("1-2.sock");
    let full = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    // Filled without waiting: each connect is made in a thread, and those still waiting are
    // left to end with the test.
    let mut queued = Vec::new();
    let (made, answered) = channel();
    for _ in 0..512 {
        let (socket, made) = (socket.clone(), made.clone());
        std::thread::spawn(move || {
            let _ = made.send(std::os::unix::net::UnixStream::connect(socket));
        });
    }
    drop(made);
    while let Ok(made) = answered.recv_timeout(Duration::from_secs(1)) {
        queued.extend(made);
    }
    let (looked, look) = channel();
    let at = folder.clone();
    std::thread::spawn(move || {
        let _ = looked.send(hold::left_running(&at));
    });
    look.recv_timeout(Duration::from_secs(5))
        .expect("the look waited on a full queue");
    assert!(
        socket.exists(),
        "a socket something listens on was taken away"
    );
    drop(full);
}

/// Runs a host at `socket` as this test's own child, and waits for it to end.
fn host_at(socket: &Path) -> std::process::ExitStatus {
    let mut host = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("session-host")
        .arg(socket)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = host.try_wait().unwrap() {
            return status;
        }
        if Instant::now() > deadline {
            // Its own child, not yet waited for, so the number is still the host's.
            let _ = host.kill();
            let _ = host.wait();
            panic!("the host neither served nor ended");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits for `file` to be written.
fn wait_for_file(file: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !file.exists() {
        assert!(Instant::now() < deadline, "{} never came", file.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Sets `path`'s permission bits.
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Cellix never ends a held program by itself (batch 5 review), whatever a shell is doing:
/// idle at a prompt that marks itself, idle at one that doesn't, waiting in a `read` typed with
/// no mark since its prompt's, waiting in its startup file's `read` after that printed a
/// prompt's mark, holding a stopped job, become another program by `exec`, or a program that
/// isn't a shell. Nobody attached, none ends when its folder is moved away, when a look at
/// where it's held fails for a while (a host's look at its own socket once ended it), or when
/// a connection to it fails for a moment (a look at what runs once took its socket away). Each
/// still answers, until the person stops it.
#[test]
fn held_programs_run_on_through_a_rename_a_failed_lookup_and_a_failed_connect() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let folder = dir.path().join("held");
    let mut end = EndHeld::new();
    let mut start = |folder: &Path, job: &Job| {
        let held = start(folder, job);
        end.hold(&held);
        held
    };
    let rc = |name: &str, body: &str| {
        let path = dir.path().join(format!("{name}.rc"));
        std::fs::write(&path, body).unwrap();
        path
    };
    let marked = rc("marked", MARKED);
    let plain = rc("plain", "PS1='$ '\n");
    let started = dir.path().join("started");
    let startup_rc = rc(
        "startup",
        &format!(
            "printf '\\033]133;A\\007'; echo started > '{}'; read -r value; echo \"got $value\"\n{MARKED}",
            started.display()
        ),
    );
    let became = dir.path().join("became");
    let exec_rc = rc(
        "exec",
        &format!(
            "exec perl -e 'open my $f, \">\", shift; close $f; $| = 1; while (<STDIN>) {{ print \"got $_\" }}' '{}'\n",
            became.display()
        ),
    );

    let idle = start(&folder, &shell_with(&project, &marked));
    let (seen, _) = attach(&idle);
    run_in(&idle, &seen, "echo marked-$((6*7))", "marked-42");
    let unmarked = start(&folder, &shell_with(&project, &plain));
    let (seen, _) = attach(&unmarked);
    run_in(&unmarked, &seen, "echo plain-$((6*7))", "plain-42");
    // Its prompt's mark is the last it printed: the command doesn't say it started.
    let reading = start(&folder, &shell_with(&project, &marked));
    let (seen, _) = attach(&reading);
    run_in(
        &reading,
        &seen,
        r#"echo ready-$((6*7)); read -r value; echo "got $value""#,
        "ready-42",
    );
    let stopped = start(&folder, &shell_with(&project, &marked));
    let (told, _) = attach(&stopped);
    // What came with its go is kept: the shell's word that it stopped can be in the same read.
    let mut text = run_in(
        &stopped,
        &told,
        r#"sh -c 'echo go-$((40+2)); kill -STOP $$; echo resumed-$((40+2))'"#,
        "go-42",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !["Stopped", "Suspended", "stopped"]
        .iter()
        .any(|w| text.contains(w))
    {
        assert!(Instant::now() < deadline, "the job never stopped: {text}");
        if let Ok(bytes) = told.recv_timeout(Duration::from_millis(100)) {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    let startup = start(&folder, &shell_with(&project, &startup_rc));
    let execd = start(&folder, &shell_with(&project, &exec_rc));
    let script = start(
        &folder,
        &job(
            "Script",
            "echo up; read l; echo \"got $l\"; sleep 600",
            &project,
        ),
    );
    let (seen, _) = attach(&script);
    read_until(&seen, "up");
    wait_for_file(&started);
    wait_for_file(&became);
    let all = [
        (
            idle,
            "a shell idle at its marked prompt",
            "echo idle-$((6*7))",
            "idle-42",
        ),
        (
            unmarked,
            "a shell idle at a prompt that isn't marked",
            "echo still-$((6*7))",
            "still-42",
        ),
        (
            reading,
            "a shell waiting in a read with no mark since its prompt",
            "7",
            "got 7",
        ),
        (stopped, "a shell holding a stopped job", "fg", "resumed-42"),
        (
            startup,
            "a shell whose startup file printed a mark and reads",
            "8",
            "got 8",
        ),
        (
            execd,
            "a shell that became another program",
            "hello",
            "got hello",
        ),
        (script, "a program that isn't a shell", "x", "got x"),
    ];
    // Nobody attached, as when the windows closed.
    for (held, ..) in &all {
        held.leave();
    }

    std::fs::rename(&project, dir.path().join("moved")).unwrap();
    // Where they're held can't be looked at for four of each host's looks.
    chmod(&folder, 0o000);
    std::thread::sleep(Duration::from_secs(2));
    chmod(&folder, 0o700);
    // A connection to each fails, and what runs is looked at then.
    for (held, ..) in &all {
        chmod(&held.socket, 0o000);
    }
    // Which holds only where permissions are kept to, as they aren't for root.
    assert!(
        Held::connect(&all[0].0.socket).is_err(),
        "a socket nobody may use was connected to: run as a user permissions apply to"
    );
    let looked = hold::left_running(&folder);
    for (held, what, ..) in &all {
        chmod(&held.socket, 0o700);
        assert!(held.socket.exists(), "{what}: its socket was taken away");
        assert!(
            held.socket.with_extension("json").exists(),
            "{what}: its notes were moved"
        );
    }
    assert!(looked.is_empty(), "{looked:?}");
    assert_eq!(hold::left_running(&folder).len(), all.len());

    // Each still answers, and the stopped job goes on.
    for (held, what, line, wanted) in &all {
        let again = Held::connect(&held.socket).unwrap_or_else(|e| panic!("{what}: {e}"));
        let (seen, over) = attach(&again);
        run_in(&again, &seen, line, wanted);
        // Then the person stops it.
        again.kill();
        let _ = over.recv_timeout(Duration::from_secs(10));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !hold::left_running(&folder).is_empty() {
        assert!(Instant::now() < deadline, "a stopped program runs on");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A program that ended with nobody attached keeps its host, to tell whoever comes how it ended.
/// Once nobody can come, its socket gone as when the folder holding it was cleared, the host
/// goes too: nothing runs to be ended, and it would otherwise wait for good.
#[test]
fn a_host_whose_program_ended_unseen_goes_once_its_socket_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Brief", "echo up; sleep 1", dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
    let socket = held.socket.clone();
    let host = cellix_agent::route::socket_peer(&socket, Duration::from_secs(5))
        .unwrap()
        .expect("the host's process") as i32;
    held.leave();
    drop(seen);
    // Ended, with nobody told: the host waits.
    std::thread::sleep(Duration::from_secs(2));
    assert!(running(host), "the host went before anyone was told");
    std::fs::remove_file(&socket).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while running(host) {
        assert!(
            Instant::now() < deadline,
            "the host waits for good with its socket gone"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A host answers only once its program's pid is beside its socket: a start that read it at
/// once, as a harness lead's start does to know later that its lead has ended, found none
/// now and then, and never saw the lead end (noend fixes' verify). Asked with no pause between
/// tries, which a start's own waits made rare.
#[test]
fn a_host_answers_only_once_its_programs_pid_is_written() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut end = EndHeld::new();
    for n in 0..5 {
        let socket = folder.join(format!("pid-{n}.sock"));
        let notes = serde_json::to_vec(&job("Shell", "sleep 30", dir.path())).unwrap();
        std::fs::write(socket.with_extension("json"), notes).unwrap();
        let mut host = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("session-host")
            .arg(&socket)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let held = loop {
            if let Ok(held) = Held::connect(&socket) {
                break held;
            }
            assert!(Instant::now() < deadline, "the host never answered");
            std::hint::spin_loop();
        };
        let pid = std::fs::read_to_string(socket.with_extension("pid"));
        end.hold(&held);
        // Reaped as it ends, so the teardown sees it gone.
        std::thread::spawn(move || host.wait());
        let pid = pid.expect("the host answered before its program's pid was written");
        assert!(
            pid.trim().parse::<u32>().is_ok_and(|pid| pid > 0),
            "{pid:?}"
        );
    }
}

/// A FIFO at `path`, with nobody at either end.
fn fifo(path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: a path this test made, as a C string.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

/// Opens the FIFO at `path` to read, without waiting, and reads what's there: a host held up
/// writing to it, under the code before, is let go.
fn drain_fifo(path: &Path) {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    if let Ok(mut reader) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        let mut sink = [0; 4096];
        let _ = reader.read(&mut sink);
        std::thread::sleep(Duration::from_millis(500));
        let _ = reader.read(&mut sink);
    }
}

/// A private folder for sessions, as `hold::start` makes one.
fn sessions(dir: &Path, name: &str) -> std::path::PathBuf {
    let folder = dir.join(name);
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    folder
}

/// Connects to the host at `socket` once it answers, within ten seconds.
fn held_at(socket: &Path) -> Held {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(held) = Held::connect(socket) {
            return held;
        }
        assert!(Instant::now() < deadline, "no host at {}", socket.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A start that gives up waiting is never taken for one that started nothing while its host
/// can still start the program, which App then runs again in a terminal of its own: a host
/// that answered too late still started it, and the job ran twice (noend final review, 1).
/// Either it says the program may run (`hold::launched`), and the late host runs it, once; or
/// it has made sure first that nothing can, and the late host runs nothing (d7a28be9 review, 3).
#[test]
fn a_start_that_gives_up_waiting_never_lets_its_program_run_twice() {
    let dir = tempfile::tempdir().unwrap();
    let cellix = env!("CARGO_BIN_EXE_cellix");
    let slow = script(
        dir.path(),
        "slow",
        &format!("sleep 3\nexec '{cellix}' \"$@\""),
    );
    let folder = dir.path().join("held");
    let ran = dir.path().join("ran");
    let job = job(
        "Slow",
        &format!("echo once >> '{}'; echo up; sleep 600", ran.display()),
        dir.path(),
    );
    let mut end = EndHeld::new();
    let failed = hold::start_named_within(
        &slow,
        &folder,
        &job,
        ["n".to_string()],
        Duration::from_secs(1),
    )
    .err()
    .expect("the start gave up");
    if hold::launched(&failed) {
        // The host comes all the same, and runs the program, once.
        let held = held_at(&folder.join("n.sock"));
        end.hold(&held);
        assert_eq!(std::fs::read_to_string(&ran).unwrap(), "once\n");
    } else {
        // The late host has its chance, and runs nothing: App runs the program, once.
        std::thread::sleep(Duration::from_secs(5));
        if let Ok(held) = Held::connect(&folder.join("n.sock")) {
            end.hold(&held);
        }
        assert!(
            !ran.exists(),
            "a start said nothing ran, and its late host ran the program: {failed}"
        );
    }
}

/// A host that can't write its program's number, as at a FIFO nobody reads, never leaves its
/// start waiting until it gives up and runs the program again: it's said to have run (noend
/// final review, 1).
#[test]
fn a_host_that_cant_write_its_programs_number_says_it_ran() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    let pid = folder.join("n.pid");
    fifo(&pid);
    let ran = dir.path().join("ran");
    let job = job(
        "Fifo",
        &format!("echo once >> '{}'; sleep 600", ran.display()),
        dir.path(),
    );
    let mut end = EndHeld::new();
    let failed = hold::start_named_within(
        Path::new(env!("CARGO_BIN_EXE_cellix")),
        &folder,
        &job,
        ["n".to_string()],
        Duration::from_secs(5),
    )
    .err();
    // A host held up on the FIFO, under the code before, is let go, and ended.
    drain_fifo(&pid);
    if let Ok(held) = Held::connect(&folder.join("n.sock")) {
        end.hold(&held);
    }
    let failed = failed.expect("a host that can't write its program's number doesn't start");
    assert!(hold::launched(&failed), "{failed}");
}

/// A start takes only its own host for its host: another listening at its name, or a link
/// there to another's socket, while the lock is still its own, was taken for it, and the
/// program's input and the word to stop went there (noend final review, 2).
#[test]
fn a_start_takes_only_its_own_host_at_its_name() {
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let cellix = env!("CARGO_BIN_EXE_cellix");
    let slow = script(
        dir.path(),
        "slow",
        &format!("sleep 2\nexec '{cellix}' \"$@\""),
    );
    let mut end = EndHeld::new();
    // Another's host, in another folder.
    let theirs = start(
        &dir.path().join("theirs"),
        &job("Theirs", "echo up; sleep 600", dir.path()),
    );
    end.hold(&theirs);
    let theirs_host = theirs.peer_pid().unwrap() as i32;
    for (name, another) in [("listener", true), ("link", false)] {
        let folder = sessions(dir.path(), name);
        let socket = folder.join("n.sock");
        let lock = folder.join("n.lock");
        let placed = {
            let (socket, theirs) = (socket.clone(), theirs.socket.clone());
            std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !lock.exists() {
                    assert!(Instant::now() < deadline, "the start never took its name");
                    std::thread::sleep(Duration::from_millis(5));
                }
                if another {
                    let listener = UnixListener::bind(&socket).unwrap();
                    listener.set_nonblocking(true).unwrap();
                    Some(listener)
                } else {
                    std::os::unix::fs::symlink(&theirs, &socket).unwrap();
                    None
                }
            })
        };
        let started = hold::start_named_within(
            &slow,
            &folder,
            &job("Mine", "echo up; sleep 600", dir.path()),
            ["n".to_string()],
            Duration::from_secs(20),
        );
        let _listener = placed.join().unwrap();
        if let Ok(held) = &started {
            end.hold(held);
        }
        assert!(
            started.is_err(),
            "the start took the {name} at its name for its host"
        );
    }
    assert!(running(theirs_host), "the other's host was ended");
}

/// What runs in a workspace is found only in its own folder, never through a link there to
/// another workspace's host, which its Stop then ended (noend final review, 3).
#[test]
fn a_look_at_what_runs_never_takes_a_host_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let mut end = EndHeld::new();
    let theirs = start(
        &dir.path().join("theirs"),
        &job("Theirs", "echo up; sleep 600", dir.path()),
    );
    end.hold(&theirs);
    let mine = sessions(dir.path(), "mine");
    let notes = serde_json::to_vec(&job("Mine", "true", dir.path())).unwrap();
    std::fs::write(mine.join("9-9.json"), notes).unwrap();
    std::os::unix::fs::symlink(&theirs.socket, mine.join("9-9.sock")).unwrap();
    assert!(
        hold::left_running(&mine).is_empty(),
        "another workspace's host was found through a link"
    );
    assert!(
        Held::connect(&mine.join("9-9.sock")).is_err(),
        "another workspace's host was reached through a link"
    );
}

/// A host whose log can't be written, as at a FIFO nobody reads, serves all the same: it
/// answered before it opened the log, and then never served (noend final review, 5).
#[test]
fn a_host_whose_log_cant_be_written_serves_all_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    let log = folder.join("n.log");
    fifo(&log);
    struct Drain(std::path::PathBuf);
    impl Drop for Drain {
        fn drop(&mut self) {
            drain_fifo(&self.0);
        }
    }
    let mut end = EndHeld::new();
    let held = hold::start_named(
        Path::new(env!("CARGO_BIN_EXE_cellix")),
        &folder,
        &job("Logged", "echo up; sleep 600", dir.path()),
        ["n".to_string()],
    )
    .unwrap();
    end.hold(&held);
    // Dropped first: a host held up on the FIFO is let go, to be ended.
    let _drain = Drain(log);
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
}

/// A test's teardown registers only the host it was given: what's at its path by then, as
/// another listener, never gets the word to stop (noend final review, 6).
#[test]
fn a_tests_teardown_registers_only_the_host_it_was_given() {
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("held");
    let held = start(&folder, &job("Mine", "echo up; sleep 600", dir.path()));
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
    let host = held.peer_pid().unwrap() as i32;
    std::fs::remove_file(&held.socket).unwrap();
    let other = UnixListener::bind(&held.socket).unwrap();
    other.set_nonblocking(true).unwrap();
    let mut end = EndHeld::new();
    end.hold(&held);
    drop(end);
    while let Ok((mut stream, _)) = other.accept() {
        // Refused on macOS once the other end has gone, which reading then says.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let mut said = Vec::new();
        let _ = stream.read_to_end(&mut said);
        assert!(
            !said.windows(5).any(|frame| frame == b"k\0\0\0\0"),
            "the teardown told another at the host's path to stop"
        );
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while running(host) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !running(host),
        "the host it was given outlived the teardown"
    );
}

/// A look at what runs never waits on notes that can't be read at once, as a FIFO's, and a
/// connection to a host whose queue is full gives up in time (noend final review, 8).
#[test]
fn a_look_at_what_runs_never_waits_on_its_notes_or_a_full_queue() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    let socket = folder.join("1-2.sock");
    let listening = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    fifo(&folder.join("1-2.json"));
    let (looked, look) = channel();
    let at = folder.clone();
    std::thread::spawn(move || {
        let _ = looked.send(hold::left_running(&at));
    });
    let found = look.recv_timeout(Duration::from_secs(5));
    drain_fifo(&folder.join("1-2.json"));
    found.expect("the look waited on notes that can't be read");
    // With notes that can be read, filled, then reached as a rejoin reaches a host.
    std::fs::remove_file(folder.join("1-2.json")).unwrap();
    let mut notes = serde_json::to_value(job("Full", "true", dir.path())).unwrap();
    notes["id"] = "0123456789abcdef0123456789abcdef".into();
    std::fs::write(folder.join("1-2.json"), notes.to_string()).unwrap();
    let (made, answered) = channel();
    for _ in 0..512 {
        let (socket, made) = (socket.clone(), made.clone());
        std::thread::spawn(move || {
            let _ = made.send(std::os::unix::net::UnixStream::connect(socket));
        });
    }
    drop(made);
    let mut queued = Vec::new();
    while let Ok(made) = answered.recv_timeout(Duration::from_secs(1)) {
        queued.extend(made);
    }
    let (reached, reach) = channel();
    let at = socket.clone();
    std::thread::spawn(move || {
        let _ = reached.send(Held::connect(&at).is_ok());
    });
    let reached = reach
        .recv_timeout(Duration::from_secs(15))
        .expect("a connection to a full queue waited for good");
    assert!(
        !reached,
        "a listener that never said who it is was taken for a host"
    );
    drop(listening);
}

/// A stand-in host at `socket`: each connection is sent `says`, a byte each `pace`, and
/// everything sent back is kept in what's returned.
fn stand_in_host(
    socket: &Path,
    says: Vec<u8>,
    pace: Duration,
) -> std::sync::Arc<std::sync::Mutex<Vec<u8>>> {
    use std::io::Read;
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let keeping = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (says, keeping) = (says.clone(), keeping.clone());
            std::thread::spawn(move || {
                let mut stream = stream;
                if let Ok(mut reading) = stream.try_clone() {
                    let keeping = keeping.clone();
                    std::thread::spawn(move || {
                        let mut buffer = [0; 256];
                        while let Ok(read) = reading.read(&mut buffer) {
                            if read == 0 {
                                break;
                            }
                            keeping.lock().unwrap().extend(&buffer[..read]);
                        }
                    });
                }
                for byte in says {
                    if pace > Duration::ZERO {
                        std::thread::sleep(pace);
                    }
                    if stream.write_all(&[byte]).is_err() {
                        return;
                    }
                }
                std::thread::sleep(Duration::from_secs(60));
            });
        }
    });
    heard
}

/// The frame a host says first: `n`, the token's length and the token.
fn ident(token: &str) -> Vec<u8> {
    let mut frame = vec![b'n'];
    frame.extend((token.len() as u32).to_be_bytes());
    frame.extend(token.as_bytes());
    frame
}

/// Notes for `name` in `folder`, with `token` as their `id` field: absent where `None`, and
/// `serde_json::Value::Null` for one that's there and null.
fn notes_with(folder: &Path, name: &str, token: Option<serde_json::Value>) {
    let mut notes = serde_json::to_value(job("Old", "true", folder)).unwrap();
    if let Some(token) = token {
        notes["id"] = token;
    }
    std::fs::write(folder.join(format!("{name}.json")), notes.to_string()).unwrap();
}

/// Notes whose token is there but isn't one, `null` among them, are never taken for notes from
/// before tokens, which have none at all: what's at their socket was joined without a word
/// (noend d7a28be9 review, 1).
#[test]
fn notes_that_name_a_token_that_isnt_one_are_never_joined_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    for (name, token) in [("1-1", serde_json::Value::Null), ("1-2", 7.into())] {
        notes_with(&folder, name, Some(token));
        let socket = folder.join(format!("{name}.sock"));
        let heard = stand_in_host(&socket, Vec::new(), Duration::ZERO);
        assert!(
            Held::connect(&socket).is_err(),
            "a host was joined though its notes named {name}'s token as no token"
        );
        assert!(heard.lock().unwrap().is_empty());
    }
}

/// A host from before tokens, whose notes have none at all, is joined without one only where
/// it can be nobody else's: right in the workspace's own hold folder, private and this user's.
/// It then says it's from an earlier Cellix (noend d7a28be9 review, 1).
#[test]
fn a_host_from_before_tokens_is_joined_only_in_its_own_private_folder() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    notes_with(&folder, "1-1", None);
    let socket = folder.join("1-1.sock");
    let _heard = stand_in_host(&socket, Vec::new(), Duration::ZERO);
    let held = Held::connect_in(&socket, &folder).expect("a host from before is joined");
    assert!(held.left_by_earlier());
    // Not the workspace's own folder.
    let other = sessions(dir.path(), "other");
    assert!(
        Held::connect_in(&socket, &other).is_err(),
        "a host from before was joined from another workspace's folder"
    );
    // A folder others can get into.
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        Held::connect_in(&socket, &folder).is_err(),
        "a host from before was joined from a folder others can get into"
    );
}

/// A workspace's hold folder that's a link to another's is never looked through: both its notes
/// and its host are genuine, and the token agrees, so the other's host was found and stopped
/// (noend d7a28be9 review, 2).
#[test]
fn a_look_at_what_runs_never_goes_through_a_linked_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut end = EndHeld::new();
    let theirs_folder = dir.path().join("theirs");
    let theirs = start(
        &theirs_folder,
        &job("Theirs", "echo up; sleep 600", dir.path()),
    );
    end.hold(&theirs);
    let mine = dir.path().join("mine");
    std::os::unix::fs::symlink(&theirs_folder, &mine).unwrap();
    assert!(
        hold::left_running(&mine).is_empty(),
        "another workspace's host was found through a linked folder"
    );
    let name = theirs.socket.file_name().unwrap();
    assert!(
        Held::connect_in(&mine.join(name), &mine).is_err(),
        "another workspace's host was joined through a linked folder"
    );
    assert!(
        hold::start(
            Path::new(env!("CARGO_BIN_EXE_cellix")),
            &mine,
            &job("Mine", "true", dir.path())
        )
        .is_err(),
        "a start went into another workspace's folder through a link"
    );
}

/// A host binds its socket at a name of its own making, and takes away only what it made: what
/// was at the name beside its socket it once used was taken away (noend d7a28be9 review, 4).
#[test]
fn a_host_never_takes_away_what_another_has_beside_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    let beside = folder.join("n.bind");
    let _another = std::os::unix::net::UnixListener::bind(&beside).unwrap();
    let mut end = EndHeld::new();
    let held = hold::start_named(
        Path::new(env!("CARGO_BIN_EXE_cellix")),
        &folder,
        &job("Mine", "echo up; sleep 600", dir.path()),
        ["n".to_string()],
    )
    .unwrap();
    end.hold(&held);
    assert!(
        std::fs::symlink_metadata(&beside).is_ok(),
        "the host took away another's socket beside its name"
    );
}

/// A connection the host can't serve, as when a thread for it can't be had, is let go, and
/// the host and its program go on: the next connection is served. A failed thread once brought
/// the host down with its program (noend d7a28be9 review, 5). In debug builds a host fails the
/// thread for its next connection that the file `<name>.refuse` beside its socket names (1 its
/// writer, 2 its reader), once.
#[test]
fn a_connection_the_host_cant_serve_is_let_go_and_the_program_runs_on() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    let mut end = EndHeld::new();
    let held = hold::start_named(
        Path::new(env!("CARGO_BIN_EXE_cellix")),
        &folder,
        &job("Mine", "echo up; sleep 600", dir.path()),
        ["n".to_string()],
    )
    .unwrap();
    end.hold(&held);
    let (seen, _) = attach(&held);
    read_until(&seen, "up");
    for refused in 1..=2 {
        std::fs::write(folder.join("n.refuse"), refused.to_string()).unwrap();
        assert!(
            Held::connect(&held.socket).is_err(),
            "a connection whose {refused} thread couldn't be had was answered"
        );
    }
    let again = Held::connect(&held.socket).expect("the host serves the next connection");
    // What the program showed, kept by the host it still runs under.
    let (seen, _) = attach(&again);
    read_until(&seen, "up");
}

/// Five seconds is all a connection is given, from its connect to the end of the token, however
/// slowly what answers says it: one a byte at a time took minutes (noend d7a28be9 review, 7).
#[test]
fn a_host_that_says_who_it_is_too_slowly_is_given_up_in_five_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let folder = sessions(dir.path(), "held");
    let token = "0123456789abcdef0123456789abcdef";
    notes_with(&folder, "1-1", Some(token.into()));
    let socket = folder.join("1-1.sock");
    let _heard = stand_in_host(&socket, ident(token), Duration::from_millis(1500));
    let began = Instant::now();
    let joined = Held::connect(&socket);
    assert!(
        began.elapsed() < Duration::from_secs(7),
        "a connection was given {:?}",
        began.elapsed()
    );
    assert!(joined.is_err());
}

/// Every look at a workspace's hold folder, join, stopped record and mark keeps to one rule:
/// the folder is this user's own all the way down from the cache. A link at `cellix` itself,
/// to another cache's, passed the check of the folder and the one it's in, and the workspace
/// found, joined and could stop the other's genuine host, took its records away and marked its
/// folder (972979ce review, 5). Run in a child of its own, as the cache is the process's.
#[test]
fn nothing_goes_through_a_link_anywhere_below_the_cache() {
    const CHILD: &str = "CELLIX_TEST_LINKED_STORE";
    let Some(cache) = std::env::var_os(CHILD) else {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir(&cache).unwrap();
        // Its output goes to a file, not the runner's, where it lands among other tests' lines
        // and hides their results from verify's count; a file, not a pipe, so nothing it started
        // that keeps it can hold the test up.
        let said = dir.path().join("child.log");
        let log = std::fs::File::create(&said).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "nothing_goes_through_a_link_anywhere_below_the_cache",
                "--nocapture",
            ])
            .env(CHILD, &cache)
            .env("XDG_CACHE_HOME", &cache)
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "a look went through a link below the cache: {}",
            std::fs::read_to_string(&said).unwrap_or_default()
        );
        return;
    };
    let cache = Path::new(&cache);
    let dir = cache.parent().unwrap();
    let project = dir.join("project");
    std::fs::create_dir(&project).unwrap();
    let folder = hold::folder_of(&project);
    assert!(folder.starts_with(cache));
    // Another cache's, with a genuine host of the same project and a record it keeps.
    let other = dir.join("other");
    let theirs = other
        .join("cellix/sessions")
        .join(folder.file_name().unwrap());
    std::fs::create_dir_all(theirs.join("stopped")).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::os::unix::fs::symlink(other.join("cellix"), cache.join("cellix")).unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    notes_with(&theirs, "1-1", Some(token.into()));
    let heard = stand_in_host(&theirs.join("1-1.sock"), ident(token), Duration::ZERO);
    std::fs::write(theirs.join("stopped/2-2.json"), "not notes").unwrap();
    assert!(
        hold::left_running(&folder).is_empty(),
        "found another's host through a link at the cache's cellix"
    );
    let socket = folder.join("1-1.sock");
    assert!(
        Held::connect_in(&socket, &folder).is_err() && Held::connect(&socket).is_err(),
        "joined another's host through a link at the cache's cellix"
    );
    let _ = hold::stopped(&folder);
    assert!(
        theirs.join("stopped/2-2.json").exists(),
        "took another's record away through a link"
    );
    hold::mark_project(&project);
    assert!(
        !theirs.join("project").exists(),
        "marked another's folder through a link"
    );
    assert!(
        heard.lock().unwrap().is_empty(),
        "another's host was told something"
    );
}

/// The rest of the store's callers keep the same rule: what lists the projects with something
/// running or open (`projects_with_activity`, and the servers `cellix server stop --all` asks,
/// `sessions_answering`, by the same walk), marks a workspace open or forgets that, and a
/// folder made for a project's sessions. Each went through a link at the cache's `cellix`:
/// another cache's projects were listed, and its marks written and taken away (9502151b
/// review, store gaps). Run in a child of its own, as the cache is the process's.
#[test]
fn nothing_is_listed_marked_or_made_through_a_link_below_the_cache() {
    const CHILD: &str = "CELLIX_TEST_LINKED_MARKS";
    let Some(cache) = std::env::var_os(CHILD) else {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir(&cache).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "nothing_is_listed_marked_or_made_through_a_link_below_the_cache",
                "--nocapture",
            ])
            .env(CHILD, &cache)
            .env("XDG_CACHE_HOME", &cache)
            .status()
            .unwrap();
        assert!(status.success(), "the store was used through a link");
        return;
    };
    use std::os::unix::fs::PermissionsExt;
    let cache = Path::new(&cache);
    let dir = cache.parent().unwrap();
    let project = dir.join("project");
    let unmade = dir.join("unmade");
    for at in [&project, &unmade] {
        std::fs::create_dir(at).unwrap();
    }
    let folder = hold::folder_of(&project);
    // Another cache's folder for the same project, marked as its.
    let other = dir.join("other");
    let sessions = other.join("cellix/sessions");
    let theirs = sessions.join(folder.file_name().unwrap());
    std::fs::create_dir_all(&theirs).unwrap();
    for at in [&other.join("cellix"), &sessions, &theirs] {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(theirs.join("project"), project.to_str().unwrap()).unwrap();
    std::os::unix::fs::symlink(other.join("cellix"), cache.join("cellix")).unwrap();

    hold::remember_open(&project);
    assert!(
        !theirs.join("open").exists(),
        "marked another's workspace open through a link"
    );
    std::fs::write(theirs.join("open"), "").unwrap();
    assert!(
        hold::projects_with_activity().is_empty(),
        "listed another's project through a link"
    );
    hold::forget_open(&project);
    assert!(
        theirs.join("open").exists(),
        "took another's mark away through a link"
    );
    hold::remember_open(&unmade);
    let made = sessions.join(hold::folder_of(&unmade).file_name().unwrap());
    assert!(!made.exists(), "made a folder through a link");
}

/// The store is made where the cache isn't there yet, as on a new account without
/// `~/.cache`, whose home is a link, as `/home/me` to another disk often is. What's above the
/// cache is the person's, and isn't held to the store's rule, which starts at the cache:
/// refused, nothing could be kept at all. A home whose folder above is root's, as `/home` is,
/// was refused the same way. Run in a child of its own, as the cache is the process's.
#[test]
fn the_store_is_made_where_the_cache_isnt_there_yet() {
    const CHILD: &str = "CELLIX_TEST_UNMADE_CACHE";
    let Some(cache) = std::env::var_os(CHILD) else {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("real-home")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("real-home"), dir.path().join("home")).unwrap();
        let cache = dir.path().join("home/.cache");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "the_store_is_made_where_the_cache_isnt_there_yet",
                "--nocapture",
            ])
            .env(CHILD, &cache)
            .env("XDG_CACHE_HOME", &cache)
            .status()
            .unwrap();
        assert!(status.success(), "the store wasn't made");
        return;
    };
    let cache = Path::new(&cache);
    let dir = cache.parent().unwrap().parent().unwrap();
    let project = dir.join("project");
    std::fs::create_dir(&project).unwrap();
    assert!(!cache.exists());
    hold::remember_open(&project);
    let folder = hold::folder_of(&project);
    assert!(folder.starts_with(cache), "{}", folder.display());
    assert!(
        folder.join("open").is_file(),
        "a workspace couldn't be marked open where the cache wasn't there yet"
    );
}

/// A machine's look at two hosts, where what one's file says it runs is the other's program now:
/// that one's work isn't known, and the other's stays its own (#381).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_look_never_gives_one_host_the_program_of_another() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut end = EndHeld::new();
    let mut hosts = Vec::new();
    let mut folders = Vec::new();
    for name in ["ours", "theirs"] {
        let project = root.join(name);
        std::fs::create_dir(&project).unwrap();
        let kept = sessions(&root, &format!("{name}-held"));
        let held = start(&kept, &job(name, "echo up; sleep 600; echo", &project));
        end.hold(&held);
        let (seen, _) = attach(&held);
        read_until(&seen, "up");
        folders.push((kept, Some(project)));
        hosts.push(held);
    }
    let pid = |held: &Held| {
        let text = std::fs::read_to_string(held.socket.with_extension("pid")).unwrap();
        text.trim().parse::<u32>().unwrap()
    };
    let look = || {
        let found = cellix::machine::look(folders.clone(), &root);
        found.expect("this machine's processes").places
    };
    // Another test's cellix that's only just starting says nothing yet, which leaves a doubt.
    let deadline = Instant::now() + Duration::from_secs(20);
    let places = loop {
        let places = look();
        if places.iter().all(|place| place.whole) {
            break places;
        }
        assert!(Instant::now() < deadline, "{places:?}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(places.len(), 2);
    for (place, held) in places.iter().zip(&hosts) {
        assert!(place.whole && place.unknown.is_empty(), "{place:?}");
        assert_eq!(place.sessions.len(), 1, "{place:?}");
        assert_eq!(place.sessions[0].program.pid, pid(held));
        assert!(place.sessions[0].proven, "{place:?}");
        assert_eq!(
            place.sessions[0].host.unwrap().pid,
            held.peer_pid().unwrap()
        );
    }

    let theirs = pid(&hosts[1]);
    std::fs::write(hosts[0].socket.with_extension("pid"), theirs.to_string()).unwrap();
    let places = look();
    let (ours, other) = (&places[0], &places[1]);
    assert!(ours.sessions.is_empty(), "{ours:?}");
    assert_eq!(ours.unknown.len(), 1, "{ours:?}");
    assert_eq!(ours.unknown[0].name, "ours");
    assert_eq!(
        ours.unknown[0].host.unwrap().pid,
        hosts[0].peer_pid().unwrap()
    );
    assert_eq!(other.sessions[0].program.pid, theirs);
    assert!(other.unknown.is_empty(), "{other:?}");

    // One that takes no more connections, as a busy one, is known by what it was started as.
    let socket = &hosts[0].socket;
    let aside = socket.with_extension("aside");
    std::fs::rename(socket, &aside).unwrap();
    drop(std::os::unix::net::UnixListener::bind(socket).unwrap());
    let places = look();
    // Its project was renamed meanwhile: it's in no row, and that's told.
    let mut renamed = folders.clone();
    renamed[0].1 = Some(root.join("renamed"));
    let part = cellix::machine::look(renamed.clone(), &root).unwrap();
    // The same where its folder can't be read.
    chmod(&folders[0].0, 0o000);
    let unread = cellix::machine::look(renamed, &root).unwrap();
    chmod(&folders[0].0, 0o700);
    std::fs::rename(&aside, socket).unwrap();
    for found in [part, unread] {
        assert!(!found.whole, "{found:?}");
        assert_eq!(found.places.len(), 1, "{found:?}");
        assert_eq!(found.places[0].sessions[0].program.pid, theirs);
    }
    assert!(places[0].sessions.is_empty(), "{places:?}");
    assert_eq!(
        places[0].unknown[0].host.unwrap().pid,
        hosts[0].peer_pid().unwrap()
    );
    assert_eq!(places[1].sessions[0].program.pid, theirs);
}

/// A look at the machine asks each host who it is and goes: whoever is joined to a busy one still
/// has all it says and its size, and one whose program ended still waits to be seen (#381).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_look_disturbs_neither_a_busy_host_nor_one_that_waits_to_be_seen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let project = root.join("shop");
    std::fs::create_dir(&project).unwrap();
    let kept = sessions(&root, "held");
    let mut end = EndHeld::new();
    let busy = "n=0; while [ $n -lt 4000 ]; do n=$((n+1)); echo line $n.; done; \
                echo all; read said; echo got $said; stty size; sleep 600; echo";
    let busy = start(&kept, &job("Busy", busy, &project));
    let (seen, _) = attach(&busy);
    let done = start(&kept, &job("Done", "echo up; sleep 1", &project));
    let (seen_done, _) = attach(&done);
    read_until(&seen_done, "up");
    let waits = done.peer_pid().unwrap() as i32;
    let at = done.socket.clone();
    // Both end with the test. What holds them only watches, which isn't seeing one end.
    end.hold(&busy);
    end.hold(&done);
    // It ends with nobody there.
    done.leave();
    drop(seen_done);

    let folders = vec![(kept, Some(project))];
    let deadline = Instant::now() + Duration::from_secs(20);
    // Till the one's program has ended, and a few times after.
    let mut after = 0;
    while after < 5 {
        let found = cellix::machine::look(folders.clone(), &root).unwrap();
        let idle = found.places.iter().flat_map(|place| &place.idle);
        after += usize::from(idle.into_iter().any(|id| id.pid as i32 == waits));
        assert!(Instant::now() < deadline, "{found:?}");
    }
    assert!(
        running(waits),
        "a look was taken for somebody seeing it end"
    );
    let said = read_until(&seen, "all");
    for n in [1, 2000, 4000] {
        assert!(said.contains(&format!("line {n}.")), "{n}");
    }
    busy.keys().unwrap().write_all(b"it\n").unwrap();
    let said = read_until(&seen, "24 80");
    assert!(said.contains("got it"), "{said}");
    // Whoever joins the other now still hears that it ended.
    let (seen, over) = attach(&held_at(&at));
    read_until(&seen, "up");
    over.recv_timeout(Duration::from_secs(10)).unwrap();
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
