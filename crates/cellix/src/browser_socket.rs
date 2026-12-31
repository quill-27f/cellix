//! terminal-browser's terminal socket, which Cellix answers so `terminal-browser open` run in
//! the side pane, `--split` or not, opens its page in Cellix's browser tab. terminal-browser
//! asks the terminal it runs in for a pane beside the caller; a program it finds at
//! `TERMINAL_BROWSER_TERMINAL_SOCKET` is that terminal. Each connection carries one request,
//! a line of JSON (`{id, method, params, caller}`), and takes one line back: `{id, result}`
//! or `{id, error: {message}}`. Before this, an agent following its terminal-browser skill
//! here asked the terminal Cellix runs in, and got an error or a pane outside Cellix.
//!
//! Every program in the side pane is in one tab, `cellix`, and a pane is a tab of the side
//! pane, by its serial. A split runs the command it's given in the browser tab, in place of
//! any page already there, as `cellix open <url>` does, and only a command that is
//! terminal-browser opening a page: what else asks to run in the pane is refused. Nothing
//! here types into a pane, so `neighbor`, `sendText` and `pasteKey` aren't offered.

use serde_json::{Value, json};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// Where terminal-browser looks for the terminal's socket.
pub const VAR: &str = "TERMINAL_BROWSER_TERMINAL_SOCKET";
/// What Cellix answers, of the protocol's methods.
pub const METHODS: [&str; 4] = ["getCurrentPane", "split", "listPanes", "focusPane"];
/// The one tab every pane is in.
pub const TAB: &str = "cellix";
/// The pane a caller that isn't one of the side pane's programs is said to be in.
pub const NO_PANE: &str = "cellix";
/// How long a request waits on the app: less than terminal-browser's own 8 seconds, so it
/// hears why rather than that nothing answered.
const ANSWER_TIME: Duration = Duration::from_secs(6);

/// What terminal-browser asks of the app.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    /// The pane the caller is in, told by the caller's process and those it was started by.
    CurrentPane {
        callers: Vec<u32>,
    },
    /// A pane running `command` beside the caller.
    Split {
        command: Vec<String>,
    },
    ListPanes,
    FocusPane(String),
}

/// A call, and where its answer goes: a result, or why there isn't one.
pub struct Asked {
    pub call: Call,
    pub reply: mpsc::Sender<Result<Value, String>>,
}

/// The socket, while this window answers on it.
pub struct Listener {
    path: PathBuf,
    made: (u64, u64),
    // The kernel releases this lock even when Ghostty ends us without Drop.
    owner: File,
    sender: crate::wake::Sender<Asked>,
    /// When the file was last looked for.
    checked: std::time::Instant,
    pub calls: Receiver<Asked>,
}

/// The socket for the workspace at `root`, beside the one agents reach it on: the same for
/// every window on the folder, so programs a window before this one started still find it.
pub fn path_for(root: &Path) -> PathBuf {
    cellix_agent::socket_path(root).with_extension("browser.sock")
}

/// `path_for`, where the sockets' folder is this user's own and closed: another account could
/// have made it first, and answered there (0.40.1).
pub fn trusted_path(root: &Path) -> Option<PathBuf> {
    let path = path_for(root);
    cellix_agent::private_beside(path.parent()?).ok()?;
    Some(path)
}

/// How often a window looks for its socket's file.
const RECHECK: Duration = Duration::from_secs(1);

/// Binds `path` and answers on it from a thread, sending what's asked to `sender`.
fn serve(path: &Path, sender: &crate::wake::Sender<Asked>) -> io::Result<((u64, u64), File)> {
    // Only in the sockets' folder seen to be this user's own and closed: in the shared
    // temporary one another account could have made it first, and answered (0.40.1).
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    cellix_agent::private_beside(folder)?;
    let mut record = tempfile::NamedTempFile::new_in(folder)?;
    record.as_file().try_lock()?;
    let listener = UnixListener::bind(path)?;
    // Closed itself too, should its folder come open while it's answered.
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let made = stamp(path)?;
    // Publish the locked record as a whole. A previous window can keep its
    // own file open without keeping the new owner's lock alive.
    write!(record, "{} {}", made.0, made.1)?;
    let owner = record.persist(path.with_extension("owner"))?;
    let sender = sender.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if !cellix_agent::route::same_user(&stream) {
                continue;
            }
            let sender = sender.clone();
            std::thread::spawn(move || answer(stream, &sender));
        }
    });
    Ok((made, owner))
}

/// The sockets' folder, held while a socket in it is replaced or taken away. It's let go of
/// out loud: a program another thread was starting has the open folder too until it runs, and
/// a lock only closed stayed held by it, so a window closing just then left its socket behind.
struct Held(File);

impl Held {
    fn wait(path: &Path) -> io::Result<Self> {
        let folder = directory(path)?;
        folder.lock()?;
        Ok(Self(folder))
    }

    /// None where it's held: the UI only ever tries, so it can return to drawing.
    fn now(path: &Path) -> Option<Self> {
        let folder = directory(path).ok()?;
        folder.try_lock().ok()?;
        Some(Self(folder))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn directory(path: &Path) -> io::Result<File> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    cellix_agent::private_beside(folder)?;
    File::open(folder)
}

fn abandoned(path: &Path, made: (u64, u64)) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(owner) = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_extension("owner"))
    else {
        return false;
    };
    if !owner.metadata().is_ok_and(|m| m.is_file()) || owner.try_lock().is_err() {
        return false;
    }
    let mut record = String::new();
    owner.take(64).read_to_string(&mut record).is_ok() && record == format!("{} {}", made.0, made.1)
}

/// What identifies a file once made, so only the socket this made is taken away.
fn stamp(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_socket() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((meta.dev(), meta.ino()))
}

impl Listener {
    /// Answers on `path`, in place of anything there: the window opened last on a folder is
    /// the one in front of the person.
    pub fn bind(path: &Path) -> io::Result<Self> {
        let _held = Held::wait(path)?;
        let _ = std::fs::remove_file(path);
        let (sender, calls) = crate::wake::channel();
        let (made, owner) = serve(path, &sender)?;
        Ok(Self {
            path: path.to_path_buf(),
            made,
            owner,
            sender,
            checked: std::time::Instant::now(),
            calls,
        })
    }

    /// Take back a missing socket or one whose matching owner lock has gone.
    /// Leave other versions' sockets alone. Never probe a listener by connecting.
    pub fn restore(&mut self) -> bool {
        if self.checked.elapsed() < RECHECK {
            return false;
        }
        self.checked = std::time::Instant::now();
        if stamp(&self.path).ok() == Some(self.made) {
            return false;
        }
        let Some(_held) = Held::now(&self.path) else {
            return false;
        };
        match stamp(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Ok(other) if other != self.made && abandoned(&self.path, other) => {
                if std::fs::remove_file(&self.path).is_err() {
                    return false;
                }
            }
            _ => return false,
        }
        match serve(&self.path, &self.sender) {
            Ok((made, owner)) => {
                self.made = made;
                self.owner = owner;
                true
            }
            Err(_) => false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(_held) = Held::now(&self.path)
            && stamp(&self.path).ok() == Some(self.made)
        {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(self.path.with_extension("owner"));
        }
    }
}

/// Reads one request, has it answered, and writes the answer.
fn answer(stream: UnixStream, sender: &crate::wake::Sender<Asked>) -> io::Result<()> {
    stream.set_read_timeout(Some(ANSWER_TIME))?;
    let mut line = String::new();
    BufReader::new(stream.try_clone()?).read_line(&mut line)?;
    let request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    let id = request["id"].clone();
    let outcome = match call_of(&request) {
        Err(why) => Err(why),
        Ok(None) => Ok(json!({"name": TAB, "methods": METHODS})),
        Ok(Some(call)) => {
            let (reply, answered) = mpsc::channel();
            sender
                .send(Asked { call, reply })
                .map_err(|_| "Cellix closed".to_string())
                .and_then(|()| {
                    answered
                        .recv_timeout(ANSWER_TIME)
                        .map_err(|_| "Cellix didn't answer in time".to_string())?
                })
        }
    };
    let reply = match outcome {
        Ok(result) => json!({"id": id, "result": result}),
        Err(message) => json!({"id": id, "error": {"message": message}}),
    };
    let mut stream = stream;
    writeln!(stream, "{reply}")?;
    stream.flush()
}

/// What a request asks: `None` for `hello`, which the socket answers itself.
fn call_of(request: &Value) -> Result<Option<Call>, String> {
    let params = &request["params"];
    let method = request["method"].as_str().unwrap_or_default();
    Ok(Some(match method {
        "hello" => return Ok(None),
        "getCurrentPane" => {
            let pid = request["caller"]["pid"].as_u64().map(|p| p as u32);
            Call::CurrentPane {
                callers: pid.map(lineage).unwrap_or_default(),
            }
        }
        "split" => {
            let command = params["command"].as_array().map(|words| {
                words
                    .iter()
                    .filter_map(|w| w.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            });
            Call::Split {
                command: command.unwrap_or_default(),
            }
        }
        "listPanes" => Call::ListPanes,
        "focusPane" => Call::FocusPane(params["pane"].as_str().unwrap_or_default().to_string()),
        "neighbor" | "sendText" | "pasteKey" => {
            return Err(format!(
                "Cellix doesn't offer {method}: nothing types into a pane of Cellix's but the \
                 person"
            ));
        }
        other => return Err(format!("Cellix doesn't know the method {other:?}")),
    }))
}

/// A process and the ones it was started by, nearest first, as far as `ps` says.
fn lineage(pid: u32) -> Vec<u32> {
    let listing = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let parents: std::collections::HashMap<u32, u32> = listing
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect();
    let mut found = vec![pid];
    let mut at = pid;
    while let Some(&parent) = parents.get(&at) {
        if parent <= 1 || found.contains(&parent) || found.len() > 64 {
            break;
        }
        found.push(parent);
        at = parent;
    }
    found
}

/// Whether a split's command is terminal-browser opening a page: its launcher, or its
/// runtime with its script, then `open`.
pub fn opens_a_page(command: &[String]) -> bool {
    let named = |word: &String| {
        Path::new(word)
            .file_name()
            .is_some_and(|name| name == "terminal-browser")
    };
    match command {
        [program, open, ..] if named(program) && open == "open" => true,
        [program, script, open, ..] => {
            named(program) && script.ends_with("main.js") && open == "open"
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_socket_without_a_matching_owner_is_never_reclaimed() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_for(dir.path());
        let mut first = Listener::bind(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let _other = UnixListener::bind(&path).unwrap();
        let other = stamp(&path).unwrap();
        let owner = path.with_extension("owner");
        std::fs::remove_file(&owner).unwrap();
        first.checked -= RECHECK * 2;
        assert!(!first.restore(), "an earlier version has no owner file");
        std::fs::write(&owner, "0 0").unwrap();
        first.checked -= RECHECK * 2;
        assert!(
            !first.restore(),
            "a stale record describes a different socket"
        );
        drop(first);
        assert_eq!(stamp(&path).unwrap(), other);
        std::fs::remove_file(owner).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    /// A program being started has every file its window has open, until it runs: a folder let
    /// go of while one was is free at once.
    #[test]
    fn the_sockets_folder_is_free_once_let_go_of_whoever_else_has_it_open() {
        let dir = tempfile::tempdir().unwrap();
        let folder = path_for(dir.path()).with_extension("held");
        let path = folder.join("b.sock");
        let held = Held::wait(&path).unwrap();
        let inherited = held.0.try_clone().unwrap();
        assert!(Held::now(&path).is_none());
        drop(held);
        assert!(Held::now(&path).is_some());
        drop(inherited);
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn a_window_whose_socket_file_went_takes_it_back_and_leaves_another_windows() {
        // Beside the sockets, the only place one is answered (0.40.1), in a folder of its own: a
        // window only tries for the folder's lock, and every other test's window takes it too.
        let dir = tempfile::tempdir().unwrap();
        let folder = path_for(dir.path()).with_extension("own");
        let path = folder.join("b.sock");
        let hello = |path: &Path| -> bool {
            let Ok(mut stream) = UnixStream::connect(path) else {
                return false;
            };
            writeln!(stream, r#"{{"id":1,"method":"hello"}}"#).unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
            line.contains("result")
        };
        let mut first = Listener::bind(&path).unwrap();
        let second = Listener::bind(&path).unwrap();
        // The newer window has it; the older leaves it be.
        first.checked -= RECHECK * 2;
        assert!(!first.restore());
        drop(second);
        assert!(!path.exists());
        assert!(!first.restore(), "not before the next look");
        first.checked -= RECHECK * 2;
        assert!(first.restore());
        assert!(hello(&path));
        let mode = std::fs::metadata(&path).unwrap().permissions();
        let mode = std::os::unix::fs::PermissionsExt::mode(&mode);
        assert_eq!(mode & 0o777, 0o600, "for this user alone (0.40.1)");
        drop(first);
        assert!(!path.exists());
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn only_terminal_browser_opening_a_page_runs_in_the_pane() {
        let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert!(opens_a_page(&words(&[
            "/opt/tb/bin/terminal-browser",
            "open",
            "https://example.com",
            "--split-dir=right"
        ])));
        assert!(opens_a_page(&words(&[
            "/x/terminal-browser.app/Contents/MacOS/terminal-browser",
            "/x/cli/dist/main.js",
            "open",
        ])));
        assert!(!opens_a_page(&words(&["sh", "-c", "rm -rf ~"])));
        assert!(!opens_a_page(&words(&["terminal-browser", "shutdown"])));
        assert!(!opens_a_page(&[]));
    }

    #[test]
    fn a_process_is_found_with_those_that_started_it() {
        let own = std::process::id();
        let found = lineage(own);
        assert_eq!(found[0], own);
        assert!(found.len() > 1, "{found:?}");
    }
}
