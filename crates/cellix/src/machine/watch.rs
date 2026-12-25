//! Reads the machine for the page that shows it, on a thread of its own: a reading asks the hosts
//! and servers, and one that hangs must hold up neither drawing nor quitting.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use super::stop::Nothing;
use super::stopping::Stopping;
use super::{Busy, Reader, Wanted};

/// How often it's read while the page is up. Shut, nothing is.
pub(super) const EVERY: Duration = Duration::from_secs(2);
/// Numbers this old aren't shown any more: they'd pass for how it is now.
const QUIET: Duration = Duration::from_secs(6);

/// Said where no reading has come for that long.
const HANGS: &str = "Nothing has been read for 6 seconds.";
/// Said where the thread that reads is gone, or couldn't be started.
const ENDED: &str = "The reading ended.";

/// The folder a test of the real program names for `Watch::stand_in`.
#[cfg(debug_assertions)]
const STAND_IN: &str = "CELLIX_STOP_STAND_IN";

/// Tells such a test that the window's loop has ended and Cellix is on its way out.
#[cfg(debug_assertions)]
pub(crate) fn leaving_for_test() {
    if let Some(at) = std::env::var_os(STAND_IN) {
        let _ = std::fs::write(std::path::Path::new(&at).join("leaving"), "");
    }
}

/// Gives a reading, told whether it's the first since the page opened.
type Read = Box<dyn FnMut(bool) -> Busy + Send>;

/// Begins a stop the person said yes to, or says why none begins.
type Stops = Box<dyn Fn(Wanted) -> Result<Stopping, Nothing>>;

/// The readings of one window. They end with it: the thread is let go of, never waited for.
pub struct Watch {
    /// Makes what reads, for the first thread and for another where that's gone.
    make: Box<dyn FnMut() -> Option<Read>>,
    /// None till the page is first opened, and once its thread is gone.
    worker: Option<Worker>,
    /// When a thread was last started, so one that keeps ending isn't started at every turn.
    tried: Option<Instant>,
    /// Which opening of the page it reads for, while it's up.
    open: Option<u64>,
    /// When the last reading was due, since the page opened.
    last: Option<Instant>,
    /// When the last one shown was done, or the page opened.
    heard: Instant,
    /// Whether the page was told it can't be read, and no reading has come since.
    failed: bool,
    /// What sends a stop, by the key its reader offers them with. None where nothing can be.
    stops: Option<Stops>,
}

/// A thread that reads, and what goes to it and comes back.
struct Worker {
    /// Asks for one, and says whether it's the first since the page opened.
    ask: Sender<bool>,
    /// Each reading, and when it was done.
    seen: Receiver<(Instant, Busy)>,
    /// Whether one was asked for and hasn't come yet: there are never two.
    waits: bool,
    /// Whether what's waited for was asked for by an opening before this one.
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
        #[cfg(debug_assertions)]
        if super::made_up() {
            return Self::stand_in();
        }
        #[cfg(unix)]
        let stops = std::sync::Arc::new(super::reader::Stops::new());
        #[cfg(unix)]
        let reads = stops.clone();
        let watch = Self::with(Box::new(move || {
            #[cfg(unix)]
            let mut reader = Reader::that_stops(reads.clone());
            #[cfg(not(unix))]
            let mut reader = Reader::default();
            Some(Box::new(move |first| {
                if first {
                    // What was used since the page was last up is of no use to one who opens it.
                    reader.forget();
                }
                reader.read()
            }))
        }));
        #[cfg(unix)]
        let watch = Self {
            stops: Some(Box::new(move |wanted| {
                Reader::begin_stop(stops.clone(), wanted)
            })),
            ..watch
        };
        Some(watch)
    }

    /// Begins the stop the person has just said yes to, one at a time however often the page was
    /// shut and opened since: this is the window's, and stays.
    pub fn stop(&self, wanted: Wanted) -> Result<Stopping, Nothing> {
        let stops = self.stops.as_ref().ok_or(Nothing::Refused)?;
        stops(wanted)
    }

    /// One whose stops send nothing. Each `waits`, then `tells` what was wanted and what became of
    /// the order by then: `sent` where it would have been, `late` where its time was over, and
    /// `taken back` where neither. It's taken for sending before it waits where `at_once`. How
    /// what was asked is after that, `how` says.
    #[cfg(any(test, debug_assertions))]
    pub(crate) fn that_stops(
        mut self,
        at_once: bool,
        waits: impl Fn() + Send + Sync + 'static,
        tells: impl Fn(Wanted, &'static str) + Send + Sync + 'static,
        how: impl Fn(super::ProcId) -> super::stop::After + Send + Sync + 'static,
    ) -> Self {
        use super::stop::{Moment, Order, Sent};
        let one = super::stopping::One::default();
        let does = std::sync::Arc::new((waits, tells, how));
        self.stops = Some(Box::new(move |wanted| {
            let (does, looks, id) = (does.clone(), does.clone(), wanted.id);
            let send = move |order: &Order| {
                let taken = at_once && order.claim(Moment::now());
                (does.0)();
                let now = Moment::now();
                let late = order.late(now);
                let sends = taken || order.claim(now);
                (does.1)(
                    wanted,
                    match (sends, late) {
                        (true, _) => "sent",
                        (false, true) => "late",
                        (false, false) => "taken back",
                    },
                );
                let sent = Sent {
                    asked: vec![id],
                    skipped: Vec::new(),
                    gone: Vec::new(),
                };
                sends.then_some(sent).ok_or(Nothing::Late)
            };
            one.begin(Moment::now(), send, move |_| (looks.2)(id))
        }));
        self
    }

    /// A made-up machine's, for a test of the real program: its stops send nothing, and speak in
    /// files of the folder `CELLIX_STOP_STAND_IN` names. `begun` is there once one waits, `go`
    /// lets it on, and `came` says what became of its order. Where there's a `runs`, the jobs whose
    /// numbers it has run on and the others end; without it, how they are isn't known.
    #[cfg(debug_assertions)]
    fn stand_in() -> Option<Self> {
        let at = std::path::PathBuf::from(std::env::var_os(STAND_IN)?);
        let name = std::env::var("CELLIX_SCENE_MACHINE").ok()?;
        let watch = Self::with(Box::new(move || {
            let last = super::scene::readings(&name).pop()?;
            Some(Box::new(move |_| last.clone()))
        }));
        let (told, runs) = (at.clone(), at.join("runs"));
        let how = move |id: super::ProcId| {
            let mut after = super::stop::After::default();
            let on = std::fs::read_to_string(&runs);
            let list = match on.as_deref() {
                Ok(on) if on.split_whitespace().any(|n| n == id.pid.to_string()) => &mut after.runs,
                Ok(_) => &mut after.ended,
                Err(_) => &mut after.unknown,
            };
            list.push(id);
            after
        };
        let waits = move || {
            let _ = std::fs::write(at.join("begun"), "");
            let until = Instant::now() + Duration::from_secs(60);
            while !at.join("go").exists() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let tells = move |_, came: &'static str| {
            let _ = std::fs::write(told.join("came"), came);
        };
        Some(watch.that_stops(false, waits, tells, how))
    }

    fn with(make: Box<dyn FnMut() -> Option<Read>>) -> Self {
        Self {
            make,
            worker: None,
            tried: None,
            open: None,
            last: None,
            heard: Instant::now(),
            failed: false,
            stops: None,
        }
    }

    /// One whose readings `read` gives, and no other after it.
    #[cfg(test)]
    pub(crate) fn by(read: impl FnMut(bool) -> Busy + Send + 'static) -> Self {
        let mut read = Some(Box::new(read) as Read);
        Self::with(Box::new(move || read.take()))
    }

    /// One that can't start a thread.
    #[cfg(test)]
    pub(crate) fn without_a_thread() -> Self {
        Self::with(Box::new(|| None))
    }

    /// One that waits, in `opening`, for a reading that was `done` and nobody has taken. The
    /// next hangs.
    #[cfg(test)]
    pub(crate) fn holding(busy: Busy, done: Instant, opening: u64) -> Self {
        let (ask, asked) = channel();
        let (tell, seen) = crate::wake::channel();
        tell.send((done, busy)).unwrap();
        let mut watch = Self::with(Box::new(|| None));
        (watch.open, watch.last) = (Some(opening), Some(Instant::now()));
        watch.worker = Some(Worker {
            ask,
            seen,
            waits: true,
            old: false,
        });
        // Both ends stay, as a thread's that hangs do.
        std::mem::forget((asked, tell));
        watch
    }

    /// Takes the reading that came, if one did, and asks for the next where it's due at `now`:
    /// at once as the page opens, then every two seconds while it's up. It never waits. Each
    /// `opening` of the page has a number of its own, so one that was shut and opened again since
    /// the last call isn't taken for the one before. Where the last reading is six seconds old, or
    /// the thread is gone, it says why, once: what's shown is of before then. The next that comes
    /// is given as any is.
    pub fn poll(
        &mut self,
        opening: Option<u64>,
        now: Instant,
    ) -> Option<Result<Busy, &'static str>> {
        let opened = opening != self.open;
        if opened {
            self.open = opening;
            (self.heard, self.failed) = (now, false);
            (self.last, self.tried) = (None, None);
            if let Some(worker) = &mut self.worker {
                worker.old = worker.waits;
            }
        }
        let had = self.worker.is_some();
        let seen = self.taken(now);
        // As the page opens there's nothing to give up yet: another thread is started for it.
        let lost = had && self.worker.is_none() && !opened;
        opening?;
        self.ask(now, seen.is_some());
        if let Some(busy) = seen {
            self.failed = false;
            return Some(Ok(busy));
        }
        // Said of a thread that's gone though another is in its place already.
        let why = if lost || self.worker.is_none() {
            ENDED
        } else if now.saturating_duration_since(self.heard) >= QUIET {
            HANGS
        } else {
            return None;
        };
        (!std::mem::replace(&mut self.failed, true)).then_some(Err(why))
    }

    /// The reading that came, but one an opening before this one asked for, which is of then, or
    /// one nobody took for so long that it's old. A thread that's gone is let go of here.
    fn taken(&mut self, now: Instant) -> Option<Busy> {
        let worker = self.worker.as_mut()?;
        match worker.seen.try_recv() {
            Ok((done, busy)) => {
                worker.waits = false;
                let age = done.elapsed();
                if std::mem::take(&mut worker.old) || age >= QUIET {
                    return None;
                }
                // It's as old as it is, however late it's taken.
                self.heard = now.checked_sub(age).unwrap_or(now);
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
        while watch.poll(UP, now).is_none() {
            assert!(Instant::now() < deadline, "the reading never came");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    const SECOND: Duration = Duration::from_secs(1);
    const UP: Option<u64> = Some(1);

    #[test]
    fn it_is_read_as_the_page_opens_and_every_two_seconds_and_never_while_shut() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        for n in 0..100 {
            assert_eq!(watch.poll(None, start + SECOND * n), None);
        }
        assert_eq!(began(&noted), None, "shut");
        // The page is opened twice.
        for open in [start + SECOND * 100, start + SECOND * 103] {
            for n in 0..2 {
                let at = open + SECOND * n;
                watch.poll(UP, at);
                // The second is due two seconds on, not one.
                assert_eq!(began(&noted), (n == 0).then_some(true), "{n}");
                if n == 0 {
                    taken(&mut watch, &go, at);
                }
            }
            watch.poll(UP, open + SECOND * 2);
            assert_eq!(began(&noted), Some(false));
            taken(&mut watch, &go, open + SECOND * 2);
            watch.poll(None, open + SECOND * 2);
            assert_eq!(began(&noted), None, "shut again");
        }
    }

    /// What was asked for before the page was shut isn't shown as what's there when it opens.
    #[test]
    fn a_reading_from_before_the_page_was_shut_is_let_go() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        watch.poll(UP, start);
        assert_eq!(began(&noted), Some(true));
        watch.poll(None, start + SECOND);
        watch.poll(UP, start + SECOND * 5);
        assert_eq!(began(&noted), None, "never two at once");
        go.send(()).unwrap();
        // The old one is let go of, and the first of this opening is asked for.
        let deadline = Instant::now() + SECOND * 20;
        while noted.try_recv() != Ok(true) {
            assert_eq!(watch.poll(UP, start + SECOND * 5), None);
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
        watch.poll(UP, start);
        assert_eq!(began(&noted), Some(true));
        let asked = Instant::now();
        for n in 0..1000 {
            let at = start + Duration::from_millis(5) * n;
            assert_eq!(watch.poll(UP, at), None);
        }
        assert!(asked.elapsed() < SECOND * 5, "{:?}", asked.elapsed());
        assert_eq!(began(&noted), None, "a second one beside it");
        // It comes after five seconds: those due at two and four are left out.
        taken(&mut watch, &go, start + SECOND * 5);
        watch.poll(UP, start + Duration::from_millis(5900));
        assert_eq!(began(&noted), None, "one right behind it");
        watch.poll(UP, start + SECOND * 6);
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
        watch.poll(UP, start);
        taken(&mut watch, &go, start);
        assert_eq!(began(&noted), Some(true));
        assert_eq!(watch.poll(UP, start + SECOND * 2), None);
        assert_eq!(began(&noted), Some(false));
        assert_eq!(watch.poll(UP, start + SECOND * 4), None);
        assert_eq!(watch.poll(UP, start + SECOND * 6), Some(Err(HANGS)));
        for n in 7..30 {
            assert_eq!(watch.poll(UP, start + SECOND * n), None, "said once");
        }
        assert_eq!(began(&noted), None, "a second one beside it");
        taken(&mut watch, &go, start + SECOND * 30);
        // Shut and opened again, it's told anew.
        watch.poll(None, start + SECOND * 31);
        assert_eq!(watch.poll(UP, start + SECOND * 32), None);
        assert_eq!(watch.poll(UP, start + SECOND * 38), Some(Err(HANGS)));
    }

    /// One done long ago that nobody took is as old as one that never came.
    #[test]
    fn a_reading_taken_late_isnt_shown_as_new() {
        let done = Instant::now().checked_sub(QUIET).unwrap();
        let mut watch = Watch::holding(Busy::default(), done, 1);
        assert_eq!(watch.poll(UP, Instant::now()), None);
    }

    /// Taken five seconds after it was done, it's shown for one more, not for six.
    #[test]
    fn a_reading_is_as_old_as_when_it_was_done() {
        let now = Instant::now();
        let done = now.checked_sub(SECOND * 5).unwrap();
        let mut watch = Watch::holding(Busy::default(), done, 1);
        assert_eq!(watch.poll(UP, now), Some(Ok(Busy::default())));
        assert_eq!(watch.poll(UP, now + SECOND), Some(Err(HANGS)));
    }

    /// Shut and opened again with no call between: what the opening before asked for isn't shown,
    /// and where it hangs that's said anew.
    #[test]
    fn each_opening_is_its_own() {
        let (mut watch, noted, go) = watch();
        let start = Instant::now();
        assert_eq!(watch.poll(UP, start), None);
        assert_eq!(watch.poll(UP, start + SECOND * 6), Some(Err(HANGS)));
        assert_eq!(began(&noted), Some(true));
        let again = Some(2);
        assert_eq!(watch.poll(again, start + SECOND * 7), None);
        let told = watch.poll(again, start + SECOND * 13);
        assert_eq!(told, Some(Err(HANGS)), "of this one too");
        // The first's comes at last, is let go of, and another is asked for.
        go.send(()).unwrap();
        let deadline = Instant::now() + SECOND * 20;
        let second = loop {
            assert_eq!(watch.poll(again, start + SECOND * 13), None, "of before");
            if let Ok(first) = noted.try_recv() {
                break first;
            }
            assert!(Instant::now() < deadline, "none asked for");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(second, "the first of its opening");
    }

    /// A thread that ends where the next reading is due has another in its place at once, and the
    /// page is told all the same.
    #[test]
    fn a_thread_replaced_at_once_is_still_told() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let made = Arc::new(AtomicUsize::new(0));
        let count = made.clone();
        let mut watch = Watch::with(Box::new(move || {
            let first = count.fetch_add(1, Ordering::SeqCst) == 0;
            let mut read = 0;
            Some(Box::new(move |_| {
                read += 1;
                if first && read == 4 {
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
                if let Some(said) = watch.poll(UP, at) {
                    return said;
                }
                assert!(Instant::now() < deadline, "nothing came of it");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        for n in [0, 2, 4] {
            assert_eq!(until(&mut watch, start + SECOND * n), Ok(Busy::default()));
        }
        assert_eq!(watch.poll(UP, start + SECOND * 6), None, "asked for");
        assert_eq!(until(&mut watch, start + SECOND * 8), Err(ENDED));
        assert_eq!(made.load(Ordering::SeqCst), 2, "at once");
        assert_eq!(until(&mut watch, start + SECOND * 8), Ok(Busy::default()));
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
                if let Some(said) = watch.poll(UP, at) {
                    return said;
                }
                assert!(Instant::now() < deadline, "nothing came of it");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        assert_eq!(until(&mut watch, start), Err(ENDED));
        for n in 1..6 {
            assert_eq!(watch.poll(UP, start + SECOND * n), None, "said once");
        }
        assert_eq!(made.load(Ordering::SeqCst), 1, "not at every turn");
        assert_eq!(until(&mut watch, start + SECOND * 6), Ok(Busy::default()));
        assert_eq!(made.load(Ordering::SeqCst), 2);
    }

    /// Where no thread can be started, that's said too.
    #[test]
    fn a_thread_that_cant_be_started_is_told() {
        let mut watch = Watch::without_a_thread();
        assert_eq!(watch.poll(UP, Instant::now()), Some(Err(ENDED)));
    }
}
