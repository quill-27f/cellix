//! A Cellix workspace's link: the child Desktop speaks the protocol to over its stdin and
//! stdout (`cellix attach --stdio`, here, through `ssh`, or on a console), one per
//! connection generation. Desktop never opens a socket itself.
//!
//! A thread reads and decodes what the child writes and wakes egui; another writes, so a
//! long paste never holds the window up. A link belongs to the generation it was made for:
//! a stale one is dropped whole, its child with it, and nothing it read reaches a newer view.

use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cellix_wire::{ClientMsg, Conn, ServerMsg, Stream, StreamOptions};

/// What's kept of what the child says on stderr: its last words, for Details and for the
/// version a refusing bridge names.
const STDERR_KEPT: usize = 4096;

/// Writes on a thread of its own, in the order given: `write` never waits on the child.
struct Queued(Sender<Vec<u8>>);

impl Queued {
    fn new(mut inner: impl Write + Send + 'static) -> Self {
        let (send, receive) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in receive {
                if inner.write_all(&bytes).and_then(|_| inner.flush()).is_err() {
                    break;
                }
            }
        });
        Self(send)
    }
}

impl Write for Queued {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .send(buf.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Keeps the last `STDERR_KEPT` bytes a reader gives.
fn keep_tail(mut reader: impl Read + Send + 'static) -> Arc<Mutex<Vec<u8>>> {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let into = kept.clone();
    std::thread::spawn(move || {
        let mut buf = [0; 1024];
        loop {
            let n = match reader.read(&mut buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut kept = into.lock().unwrap_or_else(|e| e.into_inner());
            kept.extend_from_slice(&buf[..n]);
            let over = kept.len().saturating_sub(STDERR_KEPT);
            kept.drain(..over);
        }
    });
    kept
}

pub struct Link {
    generation: u64,
    stream: Stream<ClientMsg, ServerMsg>,
    child: Option<Child>,
    status: Option<i32>,
    closed_at: Option<Instant>,
    stderr: Arc<Mutex<Vec<u8>>>,
}

impl Link {
    /// Starts `command` with its stdin and stdout as the link, calling `wake` whenever a
    /// message comes or the stream ends.
    pub fn spawn(
        mut command: Command,
        generation: u64,
        options: StreamOptions,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        // What would make the bridge think it runs inside a session of Cellix's or another
        // terminal's, as the terminal widget's children are kept from too.
        for name in [
            "CELLIX_HELD",
            "CELLIX_NAME",
            "CELLIX_AGENT",
            "TMUX",
            "STY",
            "KITTY_WINDOW_ID",
            "TERM_PROGRAM",
            "WEZTERM_PANE",
        ] {
            command.env_remove(name);
        }
        // In a test, the test's name, which a host started under it keeps beside its socket:
        // one left running says in the guard's log which test left it (harness/reap.py).
        #[cfg(test)]
        if let Some(name) = std::thread::current().name() {
            command.env("CELLIX_TEST_NAME", name);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let missing = || io::Error::other("the child has no pipe");
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let stderr = child.stderr.take().map_or_else(Default::default, keep_tail);
        Ok(Self {
            generation,
            stream: Stream::waking(stdout, Queued::new(stdin), options, wake),
            child: Some(child),
            status: None,
            closed_at: None,
            stderr,
        })
    }

    /// A link over a reader and a writer that aren't a child's: a console channel's, or a
    /// test's. It ends when the reader does, with status 0.
    pub fn over(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        generation: u64,
        options: StreamOptions,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        Self {
            generation,
            stream: Stream::waking(reader, Queued::new(writer), options, wake),
            child: None,
            status: None,
            closed_at: None,
            stderr: Default::default(),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn kill_child(&mut self) {
        self.child.as_mut().unwrap().kill().unwrap();
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Sends a message; false where the link has gone.
    pub fn send(&mut self, msg: &ClientMsg) -> bool {
        self.stream.send(msg).is_ok()
    }

    /// The next message that has come, if one has.
    pub fn recv(&mut self) -> Option<ServerMsg> {
        self.stream.try_recv()
    }

    pub fn closed(&self) -> bool {
        self.stream.closed()
    }

    /// How the link ended, once it has: the child's exit status, once the stream has ended
    /// and the child has gone (a signal is -1). None while it runs.
    pub fn ended(&mut self) -> Option<i32> {
        if self.status.is_some() {
            return self.status;
        }
        if !self.stream.closed() {
            return None;
        }
        // The child's exit and stdout EOF can both precede the last
        // stderr read. The reader holds the only other Arc until EOF.
        // Poll again on the next frame, under the same deadline in case
        // a descendant inherited the pipe. Never join on the UI thread.
        let since = self.closed_at.get_or_insert_with(Instant::now);
        let expired = since.elapsed() >= Duration::from_secs(2);
        if !expired && Arc::get_mut(&mut self.stderr).is_none() {
            return None;
        }
        self.status = match &mut self.child {
            None => Some(0),
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
                Ok(None) => {
                    // EOF usually precedes the exit status by a few milliseconds.
                    // A broken stream must not leave the window waiting forever.
                    if expired {
                        let _ = child.kill();
                    }
                    None
                }
                Err(_) => Some(-1),
            },
        };
        self.status
    }

    /// Whether the child's last words on stderr hold `words`.
    pub fn said(&self, words: &[u8]) -> bool {
        let kept = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
        kept.windows(words.len()).any(|w| w == words)
    }

    /// The last of what the child said on stderr.
    pub fn stderr(&self) -> String {
        let kept = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&kept).into_owned()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take()
            && self.status.is_none()
        {
            let _ = child.kill();
            // Reaped off the UI thread: a child slow to go never holds the window.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn the_exit_reason_waits_for_the_stderr_reader_without_blocking_the_view() {
    use std::os::unix::net::UnixStream;
    let (reader, mut writer) = UnixStream::pair().unwrap();
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exit 78"]);
    let mut link = Link::spawn(command, 1, StreamOptions::default(), || {}).unwrap();
    // Hold the diagnostic back until both stdout EOF and waitpid have
    // happened. No assumption about which thread the OS schedules first.
    link.stderr = keep_tail(reader);
    link.child.as_mut().unwrap().wait().unwrap();
    let start = Instant::now();
    while !link.closed() {
        assert!(start.elapsed() < Duration::from_secs(2));
        link.recv();
        std::thread::yield_now();
    }
    assert_eq!(link.ended(), None);
    writer.write_all(b"cellix: the folder is gone\n").unwrap();
    drop(writer);
    while link.ended().is_none() {
        assert!(start.elapsed() < Duration::from_secs(2));
        std::thread::yield_now();
    }
    assert_eq!(link.ended(), Some(78));
    assert_eq!(link.stderr(), "cellix: the folder is gone\n");

    // A descendant can inherit the pipe. It cannot hold the link open
    // past the original broken-stream deadline.
    let (inherited, _held) = UnixStream::pair().unwrap();
    let mut link = Link::over(io::empty(), io::sink(), 2, StreamOptions::default(), || {});
    link.stderr = keep_tail(inherited);
    while !link.closed() {
        assert!(start.elapsed() < Duration::from_secs(2));
        link.recv();
        std::thread::yield_now();
    }
    assert_eq!(link.ended(), None);
    link.closed_at = Some(Instant::now() - Duration::from_secs(2));
    assert_eq!(link.ended(), Some(0));
}
