// cellix-crossterm: whether an event is a key pressed or repeated or a button going down, all
// that `event::expire_partial` drops: only those answer what's on the screen. The word that the
// window went behind, a button's release that ends a drag, a paste or a terminal's reply comes
// however late.
pub(crate) fn presses(event: &crate::event::InternalEvent) -> bool {
    use crate::event::{Event, InternalEvent, KeyEventKind, MouseEventKind};
    match event {
        InternalEvent::Event(Event::Key(key)) => key.kind != KeyEventKind::Release,
        InternalEvent::Event(Event::Mouse(mouse)) => matches!(mouse.kind, MouseEventKind::Down(_)),
        _ => false,
    }
}

// cellix-crossterm: how long an Esc that ends a read may be the start of what comes next: the
// word that the window went behind, a press, a paste. Past the cut between two packets sent at
// once, too short to be felt in a key, and shorter than most hands take from Esc to a `[`. Each
// further cut of what has joined it has as long, till it's told for a paste's or the mouse's.
#[cfg(not(test))]
pub(crate) const ESC_FOR: std::time::Duration = std::time::Duration::from_millis(50);
// Its tests end that time themselves (`end_hold`), so a busy machine doesn't.
#[cfg(test)]
pub(crate) const ESC_FOR: std::time::Duration = std::time::Duration::from_secs(60);

// cellix-crossterm
pub(crate) fn esc() -> crate::event::InternalEvent {
    use crate::event::{Event, InternalEvent, KeyCode};
    InternalEvent::Event(Event::Key(KeyCode::Esc.into()))
}

// cellix-crossterm: ESC ESC, as where a person's Esc comes just before a sequence, or is pressed
// twice, or with Alt. The first is the key, given at once: takes it out of `buffer`. The second may
// begin what comes next: it stays where a byte that can follow it has come, or none has yet. If
// nothing goes on with it it was the same key, as upstream has ESC ESC.
pub(crate) fn second_esc(buffer: &mut Vec<u8>) -> bool {
    match buffer.as_slice() {
        [0x1B, 0x1B] | [0x1B, 0x1B, b']' | b'_' | b'['] => {
            buffer.remove(0);
            true
        }
        [0x1B, 0x1B, _] => {
            buffer.drain(..2);
            true
        }
        _ => false,
    }
}

#[cfg(feature = "use-dev-tty")]
pub(crate) mod tty;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) mod mio;

#[cfg(feature = "use-dev-tty")]
pub(crate) use self::tty::UnixInternalEventSource;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) use self::mio::UnixInternalEventSource;

// cellix-crossterm: a source on a terminal of the test's own, whichever source this build has.
#[cfg(test)]
mod tests {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::UnixInternalEventSource;
    use crate::event::source::EventSource;
    use crate::event::{
        Event, InternalEvent, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    };
    use crate::terminal::sys::file_descriptor::FileDesc;

    extern "C" {
        fn posix_openpt(flags: i32) -> i32;
        fn grantpt(fd: i32) -> i32;
        fn unlockpt(fd: i32) -> i32;
        fn ptsname(fd: i32) -> *const std::ffi::c_char;
        fn setsid() -> i32;
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
        fn fcntl(fd: i32, command: i32, ...) -> i32;
        fn getrlimit(of: i32, limit: *mut [u64; 2]) -> i32;
        fn setrlimit(of: i32, limit: *const [u64; 2]) -> i32;
    }

    const O_RDWR: i32 = 2;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const O_NOCTTY: i32 = 0x20000;
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    const O_NOCTTY: i32 = 0o400;

    fn owned(end: File) -> FileDesc<'static> {
        #[cfg(feature = "libc")]
        return FileDesc::new(std::os::fd::IntoRawFd::into_raw_fd(end), true);
        #[cfg(not(feature = "libc"))]
        FileDesc::Owned(end.into())
    }

    /// Its other end, and a source that reads it, raw.
    fn terminal() -> (File, UnixInternalEventSource) {
        let (main, end) = pair();
        let source = UnixInternalEventSource::from_file_descriptor(owned(end)).unwrap();
        (main, source)
    }

    /// A terminal's two ends, the second raw.
    fn pair() -> (File, File) {
        // `ptsname` gives a name kept in one place for the whole process.
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let one = ONE.lock().unwrap();
        // SAFETY: the calls take a descriptor just opened, and the name is copied at once.
        let (main, name) = unsafe {
            let fd = posix_openpt(O_RDWR | O_NOCTTY);
            assert!(fd >= 0 && grantpt(fd) == 0 && unlockpt(fd) == 0);
            let name = ptsname(fd);
            assert!(!name.is_null(), "{}", std::io::Error::last_os_error());
            let name = std::ffi::CStr::from_ptr(name).to_str().unwrap();
            (File::from_raw_fd(fd), name.to_string())
        };
        drop(one);
        let end = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(O_NOCTTY)
            .open(name)
            .unwrap();
        let mut modes = rustix::termios::tcgetattr(&end).unwrap();
        modes.make_raw();
        rustix::termios::tcsetattr(&end, rustix::termios::OptionalActions::Now, &modes).unwrap();
        assert!(end.as_raw_fd() > 2);
        (main, end)
    }

    /// Reads for `ms` at most, on a thread of its own: a source that doesn't come back fails the
    /// test, where it would have stopped it.
    fn read(source: &mut UnixInternalEventSource, ms: u64) -> Option<InternalEvent> {
        tried(source, ms).unwrap_or_else(|e| panic!("the source can't be read: {e}"))
    }

    fn tried(
        source: &mut UnixInternalEventSource,
        ms: u64,
    ) -> std::io::Result<Option<InternalEvent>> {
        let (send, read) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let event = source.try_read(Some(Duration::from_millis(ms)));
                let _ = send.send(event);
            });
            match read.recv_timeout(Duration::from_secs(20)) {
                Ok(event) => event,
                Err(_) => {
                    eprintln!("the source never came back");
                    std::process::abort();
                }
            }
        })
    }

    /// Reads till so many bytes are held, which give no event.
    fn begins(source: &mut UnixInternalEventSource, begun: usize) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while source.begun() != begun {
            assert_eq!(read(source, 5), None);
            assert!(Instant::now() < deadline, "{} held", source.begun());
        }
    }

    /// What comes of an input in slices, each read before the next is sent.
    #[derive(Clone, Copy, Debug)]
    enum Sent<'a> {
        /// So much, after which so many bytes are held of what hasn't ended.
        Read(&'a [u8], usize),
        /// An Esc's time is up, or that of what joined it.
        Over,
        /// A press's is.
        Expired,
    }
    use Sent::{Expired, Over, Read};

    fn given(sent: &[Sent]) -> Vec<InternalEvent> {
        let (mut main, mut source) = terminal();
        let mut events = Vec::new();
        for step in sent {
            match step {
                Read(bytes, begun) => {
                    let before = (events.len(), source.begun());
                    main.write_all(bytes).unwrap();
                    let deadline = Instant::now() + Duration::from_secs(20);
                    // Read once something came of it, and as much is held as should be.
                    while (events.len(), source.begun()) == before || source.begun() != *begun {
                        assert!(
                            Instant::now() < deadline,
                            "{} held at {step:?} of {sent:?}, given {events:?}",
                            source.begun()
                        );
                        events.extend(read(&mut source, 5));
                    }
                }
                Over => {
                    assert!(source.begun() > 0, "nothing begun in {sent:?}");
                    source.end_hold();
                }
                Expired => {
                    assert!(source.partial().is_some(), "nothing begun in {sent:?}");
                    source.expire_partial();
                }
            }
            while let Some(event) = read(&mut source, 5) {
                events.push(event);
            }
        }
        assert!(source.lone_esc().is_none(), "still held after {sent:?}");
        events
    }

    fn key(code: KeyCode) -> InternalEvent {
        InternalEvent::Event(Event::Key(code.into()))
    }

    fn esc() -> InternalEvent {
        key(KeyCode::Esc)
    }

    fn typed(text: &str) -> Vec<InternalEvent> {
        let event = |c: char| {
            let shift = if c.is_uppercase() {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            };
            InternalEvent::Event(Event::Key(KeyEvent::new(KeyCode::Char(c), shift)))
        };
        text.chars().map(event).collect()
    }

    fn mouse(kind: MouseEventKind) -> InternalEvent {
        InternalEvent::Event(Event::Mouse(MouseEvent {
            kind,
            column: 11,
            row: 4,
            modifiers: KeyModifiers::NONE,
        }))
    }

    /// Cut at any byte after its Esc, or after one more, read together: it's what it is whole. From
    /// where it can only be a paste or the mouse's, and from a paste's first digit, however long
    /// the rest takes.
    #[test]
    fn a_sequence_cut_anywhere_is_whole() {
        let sequences = [
            ("\x1b[O", InternalEvent::Event(Event::FocusLost)),
            ("\x1b[I", InternalEvent::Event(Event::FocusGained)),
            ("\x1b[A", key(KeyCode::Up)),
            (
                "\x1b[<0;12;5M",
                mouse(MouseEventKind::Down(MouseButton::Left)),
            ),
            (
                "\x1b[<0;12;5m",
                mouse(MouseEventKind::Up(MouseButton::Left)),
            ),
            ("\x1b[<35;12;5M", mouse(MouseEventKind::Moved)),
            (
                "\x1b[200~one\rtwo\x1b[201~",
                InternalEvent::Event(Event::Paste("one\rtwo".into())),
            ),
        ];
        for (whole, event) in &sequences {
            let bytes = whole.as_bytes();
            for (first, before) in [(&b"\x1b"[..], vec![]), (&b"\x1b\x1b"[..], vec![esc()])] {
                let mut all = before.clone();
                all.push(event.clone());
                // In two reads, the Esc ending the first.
                assert_eq!(given(&[Read(first, 1), Read(&bytes[1..], 0)]), all);
                for cut in 2..bytes.len() {
                    let (held, rest) = bytes[1..].split_at(cut - 1);
                    let two = [Read(first, 1), Read(held, cut), Read(rest, 0)];
                    assert_eq!(given(&two), all, "{whole:?} cut after {cut}");
                }
                // And each byte alone.
                let one: Vec<_> = (1..bytes.len())
                    .map(|at| {
                        Read(
                            &bytes[at..=at],
                            if at + 1 == bytes.len() { 0 } else { at + 1 },
                        )
                    })
                    .collect();
                let one = [&[Read(first, 1)][..], &one[..]].concat();
                assert_eq!(given(&one), all, "{whole:?}, each byte alone");
            }
        }
        // The second cut longer than an Esc is held: nothing is held to end then, so `Over`
        // would say so. A press has its second still, and a release always comes.
        let down = &sequences[3];
        let up = &sequences[4];
        let paste = &sequences[6];
        for (whole, event) in [down, up, paste] {
            let bytes = whole.as_bytes();
            for cut in 3..=6 {
                let (mut main, mut source) = terminal();
                main.write_all(b"\x1b").unwrap();
                begins(&mut source, 1);
                main.write_all(&bytes[1..cut]).unwrap();
                begins(&mut source, cut);
                assert!(source.lone_esc().is_none(), "{whole:?} held at {cut}");
                main.write_all(&bytes[cut..]).unwrap();
                assert_eq!(read(&mut source, 5000).as_ref(), Some(event));
            }
        }
        let late = |end: &'static [u8]| {
            given(&[
                Read(b"\x1b", 1),
                Read(b"[<0;12;5", 9),
                Expired,
                Read(end, 0),
            ])
        };
        assert_eq!(late(b"m"), [up.1.clone()]);
        // The press is dropped, and the key after it isn't.
        let dropped = given(&[
            Read(b"\x1b", 1),
            Read(b"[<0;12;5", 9),
            Expired,
            Read(b"Mx", 0),
        ]);
        assert_eq!(dropped, typed("x"));
    }

    /// Esc, once, twice at once or twice, and what's typed right behind it, are keys, in order.
    #[test]
    fn an_esc_before_a_sequence_is_an_esc() {
        let with = |text: &str| [vec![esc()], typed(text)].concat();
        let e = "\u{e9}".as_bytes();
        for first in [&b"\x1b"[..], b"\x1b\x1b"] {
            // Nothing behind it.
            assert_eq!(given(&[Read(first, 1), Over]), [esc()]);
            assert_eq!(given(&[Read(first, 1), Read(b"j", 0)]), with("j"));
            assert_eq!(given(&[Read(first, 1), Read(b"[", 2), Over]), with("["));
            let three = [Read(first, 1), Read(b"[", 2), Read(b"j", 0)];
            assert_eq!(given(&three), with("[j"));
            let three = [Read(first, 1), Read(b"[", 2), Read(e, 0)];
            assert_eq!(given(&three), with("[\u{e9}"));
            // A paste's first digits wait for what comes next, whatever it is.
            let three = [Read(first, 1), Read(b"[2", 3), Read(b"j", 0)];
            assert_eq!(given(&three), with("[2j"));
            // A sequence of its own right behind it.
            let moved = mouse(MouseEventKind::Moved);
            let own = [Read(first, 1), Read(b"\x1b[<35;12;5M", 0)];
            assert_eq!(given(&own), [esc(), moved]);
        }
        let twice = given(&[Read(b"\x1b", 1), Read(b"\x1b", 1), Over]);
        assert_eq!(twice, [esc(), esc()]);
        // All in one read.
        let up = [vec![esc(), key(KeyCode::Up)], typed("x")].concat();
        assert_eq!(given(&[Read(b"\x1b\x1b[Ax", 0)]), up);
        assert_eq!(given(&[Read(b"\x1b\x1bx", 0)]), with("x"));
        let three = given(&[Read(b"\x1b\x1b\x1b", 1), Over]);
        assert_eq!(three, [esc(), esc()]);
    }

    /// What may be a paste's opening goes on as nothing else once an Esc's time is up, nor with a
    /// fresh Esc at any time: then it was keys, given in order, and what came is what it is by
    /// itself. The rest of a paste still makes one (codex-review on ec5fd11c4, 1).
    #[test]
    fn a_pastes_opening_goes_on_as_nothing_else() {
        let lost = InternalEvent::Event(Event::FocusLost);
        let paste = InternalEvent::Event(Event::Paste("one\rtwo".into()));
        let whole = b"\x1b[200~one\rtwo\x1b[201~";
        for first in [&b"\x1b"[..], b"\x1b\x1b"] {
            for cut in 3..=5 {
                let text = std::str::from_utf8(&whole[1..cut]).unwrap();
                let keys = |more: &str| [vec![esc()], typed(text), typed(more)].concat();
                let begun = [Read(first, 1), Read(&whole[1..cut], cut)];
                let then = |rest: &[Sent<'static>]| given(&[&begun[..], rest].concat());
                assert_eq!(then(&[Over, Read(b"A", 0)]), keys("A"), "{text}");
                let expired = then(&[Over, Expired, Read(b"A", 0)]);
                assert_eq!(expired, keys("A"), "{text}");
                let behind = [keys(""), vec![lost.clone()]].concat();
                assert_eq!(then(&[Read(b"\x1b[O", 0)]), behind, "{text}");
                assert_eq!(then(&[Over, Read(b"\x1b[O", 0)]), behind, "{text}");
                let again = [keys(""), vec![esc()]].concat();
                assert_eq!(then(&[Read(b"\x1b", 1), Over]), again, "{text}");
                // The rest of the paste, at once or byte by byte, late each time.
                let pasted = if first.len() == 1 {
                    vec![paste.clone()]
                } else {
                    vec![esc(), paste.clone()]
                };
                assert_eq!(then(&[Over, Read(&whole[cut..], 0)]), pasted, "{text}");
                let mut slowly = vec![Over];
                for at in cut..6 {
                    slowly.push(Read(&whole[at..=at], at + 1));
                    slowly.push(Over);
                }
                slowly.push(Read(&whole[6..], 0));
                assert_eq!(then(&slowly), pasted, "{text}");
            }
            // One more byte of it, and then another's.
            let two = [
                Read(first, 1),
                Read(b"[2", 3),
                Over,
                Read(b"0", 4),
                Read(b"A", 0),
            ];
            assert_eq!(given(&two), [vec![esc()], typed("[20A")].concat());
        }
    }

    /// An Esc whose time is up joins nothing: a `[` after it is typed.
    #[test]
    fn a_bracket_after_an_escs_time_is_typed() {
        for first in [&b"\x1b"[..], b"\x1b\x1b"] {
            let all = [vec![esc()], typed("[O")].concat();
            assert_eq!(
                given(&[Read(first, 1), Over, Read(b"[", 0), Read(b"O", 0)]),
                all
            );
        }
    }

    #[test]
    fn a_terminal_that_closed_ends_the_read() {
        for begun in [b"".as_slice(), b"\x1b[20"] {
            let (mut main, mut source) = terminal();
            main.write_all(begun).unwrap();
            if !begun.is_empty() {
                assert_eq!(read(&mut source, 100), None);
            }
            drop(main);
            for _ in 0..2 {
                // It may say that it has closed, and gives nothing.
                let end = tried(&mut source, 200);
                assert!(matches!(end, Ok(None) | Err(_)), "{end:?}");
            }
        }
    }

    /// A read that fills the buffer and ends in an Esc, or two, holds it as a short one does: of
    /// two the first is given at once. What comes next is read as after a short one, but for a
    /// reply's start (codex-review on ec5fd11c4, 2).
    #[test]
    fn a_full_read_that_ends_in_an_esc_holds_it() {
        let with =
            |event: Option<InternalEvent>| [vec![esc()], event.into_iter().collect()].concat();
        for full in [false, true] {
            for (sent, given) in [(&b"\x1b"[..], vec![]), (&b"\x1b\x1b"[..], vec![esc()])] {
                let (_main, mut source) = terminal();
                assert_eq!(source.slice(sent, full), given, "full {full}");
                assert!(source.lone_esc().is_some(), "full {full}");
                assert_eq!(source.begun(), 1, "full {full}");
                // Nothing comes: one Esc in all.
                source.end_hold();
                assert_eq!(read(&mut source, 5).is_some(), given.is_empty());
                assert_eq!(read(&mut source, 5), None);
                assert_eq!(source.begun(), 0);
                let (_main, mut source) = terminal();
                source.slice(sent, full);
                assert_eq!(source.slice(b"[A", false), [key(KeyCode::Up)]);
            }
        }
        // A letter is no part of it: held with the Esc, it took the next sequence's Esc with it,
        // and the word that the window had gone behind (codex-review on 834fd2029, 1).
        let lost = InternalEvent::Event(Event::FocusLost);
        for late in [false, true] {
            let (_main, mut source) = terminal();
            assert_eq!(source.slice(b"\x1b", true), []);
            if late {
                source.end_hold();
            }
            assert_eq!(source.slice(b"O", false), with(typed("O").pop()));
            assert_eq!(source.slice(b"\x1b[O", false), [lost.clone()]);
        }
        let (_main, mut source) = terminal();
        let alt = KeyEvent::new(KeyCode::Char(']'), KeyModifiers::ALT);
        let alt = InternalEvent::Event(Event::Key(alt));
        let mut both = source.slice(b"\x1b\x1b", true);
        both.extend(source.slice(b"]", false));
        assert_eq!(both, with(Some(alt)));
        let mut both = source.slice(b"\x1b\x1b", true);
        both.extend(source.slice(b"j", false));
        assert_eq!(both, with(typed("j").pop()));
    }

    /// With a pipe on standard input the terminal is /dev/tty, of which macOS' poll knows nothing.
    /// It says whether there's something to read all the same, as does a descriptor of it above
    /// FD_SETSIZE, and an Esc alone doesn't hold the program in a second read. In a process of its
    /// own, whose terminal it is (codex-review on 0a3453c85, 3).
    #[test]
    fn the_terminal_behind_a_pipe_says_when_it_has_something() {
        match std::env::var(CHILD).as_deref() {
            Ok("asks") => return behind_a_pipe(),
            Ok(_) => {
                writeln!(std::io::stderr(), "done").unwrap();
                return std::thread::sleep(Duration::from_secs(60));
            }
            Err(_) => {}
        }
        let (done, ended, all) = in_a_terminal("asks", Duration::from_secs(20));
        assert!(done && ended == Ended::Well, "{done}, {ended:?}: {all:#?}");
    }

    /// One that says it's done and then doesn't end is ended, and isn't taken for one that did
    /// well: it leads a session of its own, so nothing else would end it.
    #[test]
    fn a_child_that_stays_after_its_word_is_ended() {
        let (done, ended, all) = in_a_terminal("stays", Duration::from_millis(300));
        assert!(
            done && ended == Ended::Killed,
            "{done}, {ended:?}: {all:#?}"
        );
    }

    const CHILD: &str = "CELLIX_TERMINAL_BEHIND_A_PIPE";

    #[derive(Debug, PartialEq, Eq)]
    enum Ended {
        Well,
        Badly,
        /// It had to be, and it's gone.
        Killed,
        /// Not even then.
        Stuck,
    }

    /// Runs the test above as a child with a terminal of its own and a pipe on standard input.
    /// Whether it said that it's done, how it ended, given so long for that, and what it said.
    fn in_a_terminal(does: &str, within: Duration) -> (bool, Ended, Vec<String>) {
        use std::io::{BufRead, BufReader};
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let (mut main, end) = pair();
        let (_, name) = module_path!().split_once("::").unwrap();
        let name = format!("{name}::the_terminal_behind_a_pipe_says_when_it_has_something");
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", &name, "--nocapture", "--test-threads=1"])
            .env(CHILD, does)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(end))
            .stderr(Stdio::piped());
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        const TIOCSCTTY: std::ffi::c_ulong = 0x20007461;
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        const TIOCSCTTY: std::ffi::c_ulong = 0x540E;
        // SAFETY: two system calls, which are safe between fork and exec.
        unsafe {
            child.pre_exec(|| {
                if setsid() < 0 || ioctl(1, TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = child.spawn().unwrap();
        // What its test build prints is read: a Mac's terminal holds a session's first process as
        // it ends, for as long as anything it wrote there isn't.
        let mut printed = main.try_clone().unwrap();
        std::thread::spawn(move || std::io::copy(&mut printed, &mut std::io::sink()));
        let (send, said) = mpsc::channel();
        let stderr = BufReader::new(child.stderr.take().unwrap());
        std::thread::spawn(move || {
            for line in stderr.lines().map_while(Result::ok) {
                let _ = send.send(line);
            }
        });
        let mut all = Vec::new();
        let done = loop {
            match said.recv_timeout(Duration::from_secs(20)) {
                Ok(line) if line == "an Esc, please" => main.write_all(b"\x1b").unwrap(),
                Ok(line) if line == "done" => break true,
                Ok(line) => all.push(line),
                Err(_) => break false,
            }
        };
        let gone = |child: &mut std::process::Child, within: Duration| {
            let from = Instant::now();
            loop {
                match child.try_wait() {
                    Ok(None) if from.elapsed() < within => {}
                    ended => break ended.ok().flatten(),
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let itself = gone(&mut child, if done { within } else { Duration::ZERO });
        let ended = match itself {
            Some(status) if status.success() => Ended::Well,
            Some(_) => Ended::Badly,
            None => {
                let _ = child.kill();
                gone(&mut child, Duration::from_secs(10)).map_or(Ended::Stuck, |_| Ended::Killed)
            }
        };
        (done, ended, all)
    }

    fn behind_a_pipe() {
        let say = |what: &str| writeln!(std::io::stderr(), "{what}").unwrap();
        let has_one = |tty: &FileDesc| {
            assert!(!tty.has_more(), "nothing sent");
            assert!(!tty.readable(Duration::from_millis(50)).unwrap());
            say("an Esc, please");
            assert!(tty.readable(Duration::from_secs(10)).unwrap());
            assert!(tty.has_more());
            assert_eq!(tty.read(&mut [0; 8]).unwrap(), 1);
            assert!(!tty.has_more(), "read");
        };
        let tty = crate::terminal::sys::file_descriptor::tty_fd().unwrap();
        assert!(tty.raw_fd() > 2, "standard input is the pipe");
        has_one(&tty);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        const NOFILE: i32 = 8;
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        const NOFILE: i32 = 7;
        // SAFETY: the limits are two numbers, and the descriptor is a new one, owned here alone.
        let high = unsafe {
            let mut limit = [0; 2];
            assert_eq!(getrlimit(NOFILE, &mut limit), 0);
            limit[0] = limit[0].max(2048);
            assert_eq!(setrlimit(NOFILE, &limit), 0);
            let high = fcntl(tty.raw_fd(), 0 /* F_DUPFD */, 1500);
            assert!(high >= 1500, "{}", std::io::Error::last_os_error());
            File::from_raw_fd(high)
        };
        has_one(&owned(high));
        match UnixInternalEventSource::from_file_descriptor(tty) {
            Ok(mut source) => {
                say("an Esc, please");
                begins(&mut source, 1);
                source.end_hold();
                assert_eq!(read(&mut source, 5000), Some(esc()));
            }
            // kqueue takes no /dev/tty there, so nothing reads one yet.
            Err(e) => assert!(cfg!(target_os = "macos"), "{e}"),
        }
        say("done");
    }

    /// A terminal that has closed, with nothing left, isn't said to have something.
    #[test]
    fn a_closed_terminal_has_nothing_more() {
        let (main, end) = pair();
        let end = owned(end);
        drop(main);
        let from = Instant::now();
        // Where poll says that a read would end at once, it does.
        if end.readable(Duration::from_secs(10)).unwrap_or(false) {
            assert!(!matches!(end.read(&mut [0; 8]), Ok(1..)));
        }
        assert!(from.elapsed() < Duration::from_secs(5));
    }

    /// A build has one of the two sources, so its tests show the parser of that one: the other's
    /// is the same, word for word.
    #[test]
    fn both_sources_parse_alike() {
        let parser = |file: &'static str| &file[file.find("impl Parser {").unwrap()..];
        let (mio, tty) = (include_str!("unix/mio.rs"), include_str!("unix/tty.rs"));
        assert!(parser(mio) == parser(tty), "mio.rs and tty.rs differ");
    }
}
