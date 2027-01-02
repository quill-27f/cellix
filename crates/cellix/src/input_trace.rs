//! Where input and frames go, hop by hop, for a run that asks: `CELLIX_INPUT_TRACE=<file>`.
//! Off by default, and then nothing is formatted. The window and its server append to the
//! same file, a whole line at a time, so their lines interleave in the order they happened.
//! A test that drives the binary turns it on in its own folder and shows the trace's end when
//! it fails: a key that a busy machine seemed to ignore was hunted by force for a morning
//! (0.39.0's release), and the next such failure should say where its key stopped.
//!
//! It never records what was typed or pasted: an event's kind, its length, its times, and keys
//! by name (Enter, Esc, F5), a letter only as `char`. The file is the person's alone (0600),
//! and a link, a pipe or anything but a plain file where it should be is refused rather than
//! written through. Only the server this process starts traces into it too: the shells and
//! agents it starts don't see the variable, so a Cellix run in one of them doesn't write there.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use cellix_wire::{ClientMsg, Input, Key, Mods, ServerMsg};
use crossterm::event as ct;

/// The variable that names the file.
pub const VAR: &str = "CELLIX_INPUT_TRACE";

/// An open trace file.
pub struct Trace(Mutex<File>);

impl Trace {
    /// Opens `path` to append to: made private where it's new, refused where it's a link or
    /// anything but a plain file. A pipe nobody reads is refused at once rather than waited
    /// on. A file already there must be this user's, and is made private (0600) if others
    /// could read it.
    pub fn open(path: &Path) -> Option<Self> {
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // O_NONBLOCK: opening a pipe to write blocks until someone reads it, and the
            // start would wait on it before it could be told it isn't a file.
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options.open(path).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            // SAFETY: geteuid has no preconditions.
            if metadata.uid() != unsafe { libc::geteuid() } {
                return None;
            }
            if metadata.mode() & 0o077 != 0 {
                file.set_permissions(std::fs::Permissions::from_mode(0o600))
                    .ok()?;
            }
        }
        Some(Self(Mutex::new(file)))
    }

    /// Writes one hop, as `seconds.micros pid what`.
    pub fn write(&self, what: &str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let line = format!(
            "{}.{:06} {} {what}\n",
            now.as_secs(),
            now.subsec_micros(),
            std::process::id(),
        );
        if let Ok(mut file) = self.0.lock() {
            // One write, so another process's line doesn't land inside this one.
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// The file this run traces into, as `VAR` named it when it started.
fn path() -> Option<&'static OsStr> {
    static PATH: OnceLock<Option<OsString>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os(VAR).filter(|path| !path.is_empty()))
        .as_deref()
}

/// Takes the trace's file from the environment and clears it there, so nothing this process
/// starts inherits it: a Cellix run in a shell or by an agent here would write into the same
/// trace. The server this process starts is given it again (`for_server`). The first thing
/// main does.
pub fn take() {
    let _ = path();
    // SAFETY: called first thing in main, before any other thread exists.
    unsafe { std::env::remove_var(VAR) };
}

/// The variable and its file, for the server this process starts, which traces into the same
/// file: None when this run doesn't trace.
pub fn for_server() -> Option<(&'static str, &'static OsStr)> {
    path().map(|path| (VAR, path))
}

fn trace() -> Option<&'static Trace> {
    static TRACE: OnceLock<Option<Trace>> = OnceLock::new();
    TRACE
        .get_or_init(|| Trace::open(Path::new(path()?)))
        .as_ref()
}

/// Whether this run traces: what's only for the trace is made only then.
pub fn on() -> bool {
    trace().is_some()
}

/// Notes one hop, with `what` made only when the trace is on.
pub fn note(what: impl FnOnce() -> String) {
    if let Some(trace) = trace() {
        trace.write(&what());
    }
}

fn mods(mods: Mods) -> String {
    let mut held = String::new();
    for (on, name) in [
        (mods.ctrl, "ctrl+"),
        (mods.alt, "alt+"),
        (mods.shift, "shift+"),
        (mods.cmd, "cmd+"),
    ] {
        if on {
            held.push_str(name);
        }
    }
    held
}

/// A key by its name, a letter or digit only as what it is.
fn key(key: &Key) -> String {
    match key {
        Key::Char(_) => "char".into(),
        Key::Number(_) => "number".into(),
        Key::F(n) => format!("F{n}"),
        named => format!("{named:?}"),
    }
}

/// An input as it goes to the server, without what it typed.
pub fn input(input: &Input) -> String {
    match input {
        Input::Key {
            key: k,
            mods: m,
            repeat,
        } => {
            format!(
                "key {}{}{}",
                mods(*m),
                key(k),
                if *repeat { " repeat" } else { "" }
            )
        }
        Input::Text(text) => format!("text of {} chars", text.chars().count()),
        Input::Mouse {
            kind, steps, x, y, ..
        } => format!("mouse {kind:?} x{steps} at {x:.2},{y:.2}"),
    }
}

/// A terminal's event as crossterm read it, without what it typed or pasted.
pub fn event(event: &ct::Event) -> String {
    match event {
        ct::Event::Key(press) => {
            let held = mods(Mods {
                ctrl: press.modifiers.contains(ct::KeyModifiers::CONTROL),
                alt: press.modifiers.contains(ct::KeyModifiers::ALT),
                shift: press.modifiers.contains(ct::KeyModifiers::SHIFT),
                cmd: press.modifiers.contains(ct::KeyModifiers::SUPER),
            });
            let name = match press.code {
                ct::KeyCode::Char(_) => "char".to_string(),
                ct::KeyCode::F(n) => format!("F{n}"),
                named => format!("{named:?}"),
            };
            format!("key {held}{name} {:?}", press.kind)
        }
        ct::Event::Paste(text) => format!("paste of {} chars", text.chars().count()),
        ct::Event::Mouse(mouse) => format!("mouse {:?}", mouse.kind),
        ct::Event::Resize(cols, rows) => format!("resize {cols}x{rows}"),
        ct::Event::FocusGained => "focus gained".into(),
        ct::Event::FocusLost => "focus lost".into(),
        other => variant(other),
    }
}

/// What the window sends, by its kind: an input as `input` says it, a frame's number, a size.
pub fn client_msg(msg: &ClientMsg) -> String {
    match msg {
        ClientMsg::Input(said) => format!("Input {}", input(said)),
        ClientMsg::Ack { seq } => format!("Ack {seq}"),
        ClientMsg::Resize(display) => format!(
            "Resize {}x{} cell {:?} interface {}",
            display.cols, display.rows, display.cell, display.interface_size
        ),
        other => variant(other),
    }
}

/// What the server sends, by its kind, a frame with its number and size.
pub fn server_msg(msg: &ServerMsg) -> String {
    match msg {
        ServerMsg::Frame(frame) => format!(
            "Frame {} on {} {}x{}",
            frame.seq, frame.base, frame.size.0, frame.size.1
        ),
        other => variant(other),
    }
}

/// The name a value's `Debug` text starts with, its variant's, without formatting what it
/// carries: a document's text or a state window's snapshot would be formatted whole only to
/// be dropped, on every message, in every test that runs with the trace on.
fn variant(value: &impl std::fmt::Debug) -> String {
    /// Keeps the first word written, and fails the write at the first character after it, so
    /// `Debug` stops there and formats nothing more.
    struct FirstWord(String);
    impl std::fmt::Write for FirstWord {
        fn write_str(&mut self, said: &str) -> std::fmt::Result {
            match said.find(|c: char| !(c.is_alphanumeric() || c == '_')) {
                Some(end) => {
                    self.0.push_str(&said[..end]);
                    Err(std::fmt::Error)
                }
                None => {
                    self.0.push_str(said);
                    Ok(())
                }
            }
        }
    }
    let mut word = FirstWord(String::new());
    let _ = std::fmt::write(&mut word, format_args!("{value:?}"));
    word.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was typed or pasted never reaches the trace: a letter is `char`, text and a paste
    /// are their lengths, and a key with a name keeps it.
    #[test]
    fn the_trace_says_no_typed_or_pasted_words() {
        let secret = "hunter2 my password";
        let said = [
            input(&Input::Text(secret.into())),
            input(&Input::Key {
                key: Key::Char('h'),
                mods: Mods::default(),
                repeat: false,
            }),
            event(&ct::Event::Paste(secret.into())),
            event(&ct::Event::Key(ct::KeyEvent::new(
                ct::KeyCode::Char('h'),
                ct::KeyModifiers::CONTROL,
            ))),
            client_msg(&ClientMsg::Input(Input::Text(secret.into()))),
            client_msg(&ClientMsg::Transfer(secret.into())),
        ];
        for line in &said {
            assert!(!line.contains("hunter2"), "{line}");
        }
        assert_eq!(said[0], "text of 19 chars");
        assert_eq!(said[1], "key char");
        assert_eq!(said[2], "paste of 19 chars");
        assert_eq!(said[3], "key ctrl+char Press");
        assert_eq!(said[5], "Transfer");
        let named = input(&Input::Key {
            key: Key::Esc,
            mods: Mods::default(),
            repeat: false,
        });
        assert_eq!(named, "key Esc");
        assert_eq!(
            event(&ct::Event::Key(ct::KeyCode::Enter.into())),
            "key Enter Press"
        );
    }

    /// The file is the person's alone, and a link where it should be isn't followed: the
    /// trace is off rather than written through it.
    #[cfg(unix)]
    #[test]
    fn the_trace_file_is_private_and_never_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace.log");
        let trace = Trace::open(&path).expect("a new file opens");
        trace.write("key Esc");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .ends_with(" key Esc\n")
        );
        let target = dir.path().join("elsewhere");
        std::fs::write(&target, "").unwrap();
        let link = dir.path().join("link.log");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(Trace::open(&link).is_none(), "a link is refused");
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "",
            "nothing written through it"
        );
        assert!(Trace::open(dir.path()).is_none(), "a folder is refused");
    }

    /// A message's kind is named without formatting what it carries: a big snapshot or a
    /// file's text isn't formatted only to be dropped.
    #[test]
    fn a_message_s_kind_is_named_without_formatting_what_it_carries() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static FORMATTED: AtomicUsize = AtomicUsize::new(0);
        struct Carried;
        impl std::fmt::Debug for Carried {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                FORMATTED.fetch_add(1, Ordering::SeqCst);
                f.write_str("a whole file's text")
            }
        }
        #[derive(Debug)]
        #[allow(dead_code, reason = "only its Debug is read")]
        enum Message {
            Snapshot(Carried),
            Document { text: Carried },
            Quiet,
        }
        assert_eq!(variant(&Message::Snapshot(Carried)), "Snapshot");
        assert_eq!(variant(&Message::Document { text: Carried }), "Document");
        assert_eq!(variant(&Message::Quiet), "Quiet");
        assert_eq!(
            FORMATTED.load(Ordering::SeqCst),
            0,
            "what it carried was formatted"
        );
        assert_eq!(
            client_msg(&ClientMsg::Transfer("x".repeat(1 << 20))),
            "Transfer"
        );
    }

    /// A pipe where the file should be doesn't hold the start up: refused at once, with nobody
    /// reading it. A file already there that others could read is made the person's alone.
    #[cfg(unix)]
    #[test]
    fn the_trace_never_waits_on_a_pipe_and_keeps_an_old_file_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe.log");
        let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        // SAFETY: a path made here, as a C string.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (said, opened) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = said.send(Trace::open(&pipe).is_some());
        });
        let opened = opened
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("opening a pipe nobody reads waited");
        assert!(!opened, "a pipe is refused");
        let old = dir.path().join("old.log");
        std::fs::write(&old, "").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
        Trace::open(&old)
            .expect("this user's own file opens")
            .write("key Esc");
        let mode = std::fs::metadata(&old).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
    }
}
