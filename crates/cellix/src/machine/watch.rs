//! Reads the machine for the page that shows it, on a thread of its own: a reading asks the hosts
//! and servers, and one that hangs must hold up neither drawing nor quitting.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use super::{Busy, Reader};

/// How often it's read while the page is up. Shut, nothing is.
pub(super) const EVERY: Duration = Duration::from_secs(2);

/// The readings of one window. They end with it: the thread is let go of, never waited for.
pub struct Watch {
    /// Asks for one, and says whether it's the first since the page opened.
    ask: Sender<bool>,
    seen: Receiver<Busy>,
    /// Whether one was asked for and hasn't come yet: there are never two.
    waits: bool,
    /// When the last was due, since the page opened: None while it's shut.
    last: Option<Instant>,
    /// Whether what's waited for was asked for before the page was shut.
    old: bool,
}

impl Watch {
    /// None where no thread can be started, or where what's shown is made up.
    pub fn start() -> Option<Self> {
        if super::made_up() {
            return None;
        }
        let mut reader = Reader::default();
        Self::by(move |first| {
            if first {
                // What was used since the page was last up is of no use to one who opens it.
                reader.forget();
            }
            reader.read()
        })
    }

    /// The same, with what `read` gives, told whether it's the first since the page opened.
    pub(crate) fn by(mut read: impl FnMut(bool) -> Busy + Send + 'static) -> Option<Self> {
        let (ask, asked) = channel();
        // A window at rest is woken by the reading, and draws it as it comes.
        let (tell, seen) = crate::wake::channel();
        let thread = std::thread::Builder::new().name("machine".into());
        let reads = move || {
            while let Ok(first) = asked.recv() {
                if tell.send(read(first)).is_err() {
                    break;
                }
            }
        };
        thread.spawn(reads).ok()?;
        Some(Self {
            ask,
            seen,
            waits: false,
            last: None,
            old: false,
        })
    }

    /// Takes the reading that came, if one did, and asks for the next where it's due at `now`:
    /// at once as the page opens, then every two seconds while it's `open`. It never waits.
    pub fn poll(&mut self, open: bool, now: Instant) -> Option<Busy> {
        let seen = match self.seen.try_recv() {
            Ok(seen) => {
                self.waits = false;
                // Asked for before the page was shut, it's of then.
                (!std::mem::take(&mut self.old)).then_some(seen)
            }
            Err(TryRecvError::Empty) => None,
            // Its thread is gone. Nothing more comes, and nothing is asked of it.
            Err(TryRecvError::Disconnected) => return None,
        };
        if !open {
            self.last = None;
            self.old = self.waits;
            return None;
        }
        if self.waits {
            return seen;
        }
        let Some(last) = self.last else {
            self.last = Some(now);
            self.waits = self.ask.send(true).is_ok();
            return seen;
        };
        // By the clock, not by when the last one came: a slow one skips those that fell due
        // meanwhile, and isn't followed by the next at once.
        let turns = now.saturating_duration_since(last).as_millis() / EVERY.as_millis();
        if turns > 0 {
            self.last = Some(last + EVERY * u32::try_from(turns).unwrap_or(u32::MAX));
            if seen.is_none() {
                self.waits = self.ask.send(false).is_ok();
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::RecvTimeoutError;

    use super::*;

    /// A watch whose readings the test hands out: whether each was the first since the page
    /// opened, and what ends it.
    fn watch() -> (Watch, Receiver<bool>, Sender<()>) {
        let (note, noted) = channel();
        let (go, wait) = channel::<()>();
        let watch = Watch::by(move |first| {
            let _ = note.send(first);
            let _ = wait.recv();
            Busy::default()
        });
        (watch.unwrap(), noted, go)
    }

    /// Which reading began, given a moment: None where none did.
    fn began(noted: &Receiver<bool>) -> Option<bool> {
        noted.recv_timeout(Duration::from_millis(100)).ok()
    }

    /// Lets the reading that runs end, and takes it at `now`.
    fn taken(watch: &mut Watch, go: &Sender<()>, now: Instant) {
        go.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while watch.poll(true, now).is_none() {
            assert!(Instant::now() < deadline, "the reading never came");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn it_is_read_as_the_page_opens_and_every_two_seconds_and_never_while_shut() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        for n in 0..100 {
            assert_eq!(watch.poll(false, start + SECOND * n), None);
        }
        assert_eq!(began(&noted), None, "shut");
        // The page is opened twice.
        for open in [start + SECOND * 100, start + SECOND * 103] {
            for n in 0..2 {
                let at = open + SECOND * n;
                watch.poll(true, at);
                // The second is due two seconds on, not one.
                assert_eq!(began(&noted), (n == 0).then_some(true), "{n}");
                if n == 0 {
                    taken(&mut watch, &go, at);
                }
            }
            watch.poll(true, open + SECOND * 2);
            assert_eq!(began(&noted), Some(false));
            taken(&mut watch, &go, open + SECOND * 2);
            watch.poll(false, open + SECOND * 2);
            assert_eq!(began(&noted), None, "shut again");
        }
    }

    /// What was asked for before the page was shut isn't shown as what's there when it opens.
    #[test]
    fn a_reading_from_before_the_page_was_shut_is_let_go() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        watch.poll(true, start);
        assert_eq!(began(&noted), Some(true));
        watch.poll(false, start + SECOND);
        watch.poll(true, start + SECOND * 5);
        assert_eq!(began(&noted), None, "never two at once");
        go.send(()).unwrap();
        // The old one is let go of, and the first of this opening is asked for.
        let deadline = Instant::now() + SECOND * 20;
        while noted.try_recv() != Ok(true) {
            assert_eq!(watch.poll(true, start + SECOND * 5), None);
            assert!(Instant::now() < deadline, "none was asked for");
            std::thread::sleep(Duration::from_millis(1));
        }
        taken(&mut watch, &go, start + SECOND * 5);
    }

    /// One that hangs is waited for by nobody: no other begins, the window goes on, and it can
    /// be left. The next after it comes in its own turn.
    #[test]
    fn a_reading_that_hangs_holds_up_nothing() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        watch.poll(true, start);
        assert_eq!(began(&noted), Some(true));
        let asked = Instant::now();
        for n in 0..1000 {
            let at = start + Duration::from_millis(5) * n;
            assert_eq!(watch.poll(true, at), None);
        }
        assert!(asked.elapsed() < SECOND * 5, "{:?}", asked.elapsed());
        assert_eq!(began(&noted), None, "a second one beside it");
        // It comes after five seconds: those due at two and four are left out.
        taken(&mut watch, &go, start + SECOND * 5);
        watch.poll(true, start + Duration::from_millis(5900));
        assert_eq!(began(&noted), None, "one right behind it");
        watch.poll(true, start + SECOND * 6);
        assert_eq!(began(&noted), Some(false));
        // The window goes while this one hangs.
        let left = Instant::now();
        drop(watch);
        assert!(left.elapsed() < SECOND * 5, "{:?}", left.elapsed());
        // And its thread ends once the reading does.
        go.send(()).unwrap();
        let ended = noted.recv_timeout(SECOND * 20);
        assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
    }
}
