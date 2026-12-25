//! Reads the machine for the page that shows it, on a thread of its own: a reading asks the hosts
//! and servers, and one that hangs must hold up neither drawing nor quitting.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use super::{Busy, Reader};

/// How often it's read while the page is up. Shut, nothing is.
pub(super) const EVERY: Duration = Duration::from_secs(2);
/// Numbers this old aren't shown any more: they'd pass for how it is now.
const QUIET: Duration = Duration::from_secs(6);

/// Said where no reading has come for that long.
const HANGS: &str = "Nothing has been read for 6 seconds.";
/// Said where the thread that reads is gone, or couldn't be started.
const ENDED: &str = "The reading ended.";

/// Gives a reading, told whether it's the first since the page opened.
type Read = Box<dyn FnMut(bool) -> Busy + Send>;

/// The readings of one window. They end with it: the thread is let go of, never waited for.
pub struct Watch {
    /// Makes what reads, for the first thread and for another where that's gone.
    make: Box<dyn FnMut() -> Option<Read>>,
    /// None till the page is first opened, and once its thread is gone.
    worker: Option<Worker>,
    /// When a thread was last started, so one that keeps ending isn't started at every turn.
    tried: Option<Instant>,
    open: bool,
    /// When the last reading was due, since the page opened.
    last: Option<Instant>,
    /// When the last one came, or the page opened.
    heard: Instant,
    /// Whether the page was told it can't be read, and no reading has come since.
    failed: bool,
}

/// A thread that reads, and what goes to it and comes back.
struct Worker {
    /// Asks for one, and says whether it's the first since the page opened.
    ask: Sender<bool>,
    /// Each reading, and when it was done.
    seen: Receiver<(Instant, Busy)>,
    /// Whether one was asked for and hasn't come yet: there are never two.
    waits: bool,
    /// Whether what's waited for was asked for before the page was shut.
    old: bool,
}

impl Worker {
    fn start(mut read: Read) -> Option<Self> {
        let (ask, asked) = channel();
        // A window at rest is woken by the reading, and draws it as it comes.
        let (tell, seen) = crate::wake::channel();
        let thread = std::thread::Builder::new().name("machine".into());
        let reads = move || {
            while let Ok(first) = asked.recv() {
                let busy = read(first);
                if tell.send((Instant::now(), busy)).is_err() {
                    break;
                }
            }
        };
        thread.spawn(reads).ok()?;
        Some(Self {
            ask,
            seen,
            waits: false,
            old: false,
        })
    }
}

impl Watch {
    /// None where what's shown is made up.
    pub fn start() -> Option<Self> {
        if super::made_up() {
            return None;
        }
        Some(Self::with(Box::new(|| {
            let mut reader = Reader::default();
            Some(Box::new(move |first| {
                if first {
                    // What was used since the page was last up is of no use to one who opens it.
                    reader.forget();
                }
                reader.read()
            }))
        })))
    }

    fn with(make: Box<dyn FnMut() -> Option<Read>>) -> Self {
        Self {
            make,
            worker: None,
            tried: None,
            open: false,
            last: None,
            heard: Instant::now(),
            failed: false,
        }
    }

    /// One whose readings `read` gives, and no other after it.
    #[cfg(test)]
    pub(crate) fn by(read: impl FnMut(bool) -> Busy + Send + 'static) -> Self {
        let mut read = Some(Box::new(read) as Read);
        Self::with(Box::new(move || read.take()))
    }

    /// Takes the reading that came, if one did, and asks for the next where it's due at `now`:
    /// at once as the page opens, then every two seconds while it's `open`. It never waits. Where
    /// none has come for six seconds, or the thread is gone, it says why, once: what's shown is of
    /// before then. The next that comes is given as any is.
    pub fn poll(&mut self, open: bool, now: Instant) -> Option<Result<Busy, &'static str>> {
        if open && !self.open {
            (self.heard, self.failed, self.tried) = (now, false, None);
        }
        self.open = open;
        let seen = self.taken(now);
        if !open {
            self.last = None;
            if let Some(worker) = &mut self.worker {
                worker.old = worker.waits;
            }
            return None;
        }
        self.ask(now, seen.is_some());
        if let Some(busy) = seen {
            self.failed = false;
            return Some(Ok(busy));
        }
        let why = match &self.worker {
            None => ENDED,
            Some(_) if now.saturating_duration_since(self.heard) >= QUIET => HANGS,
            Some(_) => return None,
        };
        (!std::mem::replace(&mut self.failed, true)).then_some(Err(why))
    }

    /// The reading that came, but one asked for before the page was shut, which is of then, or one
    /// nobody took for so long that it's old. A thread that's gone is let go of here.
    fn taken(&mut self, now: Instant) -> Option<Busy> {
        let worker = self.worker.as_mut()?;
        match worker.seen.try_recv() {
            Ok((done, busy)) => {
                worker.waits = false;
                if std::mem::take(&mut worker.old) || done.elapsed() >= QUIET {
                    return None;
                }
                self.heard = now;
                Some(busy)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                None
            }
        }
    }

    /// Asks for the next where it's due, but beside one that runs, or right after one that `came`.
    fn ask(&mut self, now: Instant, came: bool) {
        if self.worker.as_ref().is_some_and(|worker| worker.waits) {
            return;
        }
        let first = self.last.is_none();
        let last = *self.last.get_or_insert(now);
        // By the clock, not by when the last one came: a slow one skips those that fell due
        // meanwhile, and isn't followed by the next at once.
        let turns = now.saturating_duration_since(last).as_millis() / EVERY.as_millis();
        if turns > 0 {
            self.last = Some(last + EVERY * u32::try_from(turns).unwrap_or(u32::MAX));
        }
        if came || !(first || turns > 0) {
            return;
        }
        // Another thread only where the one before is gone: one that hangs is waited for.
        let mut fresh = first;
        if self.worker.is_none() {
            let since = |tried| now.saturating_duration_since(tried) >= QUIET;
            if !self.tried.is_none_or(since) {
                return;
            }
            self.tried = Some(now);
            self.worker = (self.make)().and_then(Worker::start);
            fresh = true;
        }
        if let Some(worker) = &mut self.worker {
            worker.waits = worker.ask.send(fresh).is_ok();
        }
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
        (watch, noted, go)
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

    /// After one good reading the next hangs: at six seconds the page is told once that it can't be
    /// read. No other is begun meanwhile, and the one that hung puts it right as it comes.
    #[test]
    fn numbers_nobody_renews_are_given_up_and_come_back() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        watch.poll(true, start);
        taken(&mut watch, &go, start);
        assert_eq!(began(&noted), Some(true));
        assert_eq!(watch.poll(true, start + SECOND * 2), None);
        assert_eq!(began(&noted), Some(false));
        assert_eq!(watch.poll(true, start + Duration::from_millis(5900)), None);
        assert_eq!(watch.poll(true, start + SECOND * 6), Some(Err(HANGS)));
        for n in 7..30 {
            assert_eq!(watch.poll(true, start + SECOND * n), None, "said once");
        }
        assert_eq!(began(&noted), None, "a second one beside it");
        taken(&mut watch, &go, start + SECOND * 30);
        // Shut and opened again, it's told anew.
        watch.poll(false, start + SECOND * 31);
        assert_eq!(watch.poll(true, start + SECOND * 32), None);
        assert_eq!(watch.poll(true, start + SECOND * 38), Some(Err(HANGS)));
    }

    /// One done long ago that nobody took is as old as one that never came.
    #[test]
    fn a_reading_taken_late_isnt_shown_as_new() {
        let (mut watch, ..) = watch();
        let (ask, _asked) = channel();
        let (tell, seen) = crate::wake::channel();
        let done = Instant::now().checked_sub(QUIET).unwrap();
        tell.send((done, Busy::default())).unwrap();
        watch.worker = Some(Worker {
            ask,
            seen,
            waits: true,
            old: false,
        });
        assert_eq!(watch.poll(true, Instant::now()), None);
    }

    /// Its thread gone, the page is told at once, and another is started in its place: after a
    /// while, and only then, so there's one at a time.
    #[test]
    fn a_thread_thats_gone_is_told_and_replaced() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let made = Arc::new(AtomicUsize::new(0));
        let runs = Arc::new(AtomicUsize::new(0));
        let count = made.clone();
        let mut watch = Watch::with(Box::new(move || {
            let nth = count.fetch_add(1, Ordering::SeqCst);
            let runs = runs.clone();
            Some(Box::new(move |_| {
                assert_eq!(runs.fetch_add(1, Ordering::SeqCst), 0, "two at once");
                runs.fetch_sub(1, Ordering::SeqCst);
                if nth == 0 {
                    // As a panic, with nothing printed.
                    std::panic::resume_unwind(Box::new(()));
                }
                Busy::default()
            }))
        }));
        let start = Instant::now();
        let until = |watch: &mut Watch, at: Instant| {
            let deadline = Instant::now() + SECOND * 20;
            loop {
                if let Some(said) = watch.poll(true, at) {
                    return said;
                }
                assert!(Instant::now() < deadline, "nothing came of it");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        assert_eq!(until(&mut watch, start), Err(ENDED));
        for n in 1..6 {
            assert_eq!(watch.poll(true, start + SECOND * n), None, "said once");
        }
        assert_eq!(made.load(Ordering::SeqCst), 1, "not at every turn");
        assert_eq!(until(&mut watch, start + SECOND * 6), Ok(Busy::default()));
        assert_eq!(made.load(Ordering::SeqCst), 2);
    }

    /// Where no thread can be started, that's said too.
    #[test]
    fn a_thread_that_cant_be_started_is_told() {
        let mut watch = Watch::with(Box::new(|| None));
        assert_eq!(watch.poll(true, Instant::now()), Some(Err(ENDED)));
    }
}
