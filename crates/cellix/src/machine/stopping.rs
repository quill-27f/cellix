//! One stop, from the person's answer to what came of it (#381). It has a thread of its own, so a
//! reading that hangs doesn't hold it up, and the window waits for neither: it keeps the time
//! itself, and takes the order back where nothing was sent in it.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::ProcId;
use super::stop::{After, Moment, Nothing, Order, Sent};

/// How long those that were asked are looked at, to say how they are.
pub(super) const LOOKS: Duration = Duration::from_secs(5);
/// Without a word for this long after the answer, what came of a signal that went isn't known.
const SILENT: Duration = Duration::from_secs(20);

/// What the thread says, in this order: what was sent, and then how those are.
enum Said {
    Sent(Result<Sent, Nothing>),
    After(After),
}

/// What came of a stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came {
    /// No signal went, and why.
    Nothing(Nothing),
    /// So many were asked, and that's how they are; so many of the job weren't, as they had
    /// changed or couldn't be.
    Asked {
        asked: usize,
        after: After,
        skipped: usize,
    },
    /// A signal went, or may have, and there's no word of what came of it.
    Unsure,
}

/// A stop that's under way. Let go of, it's taken back where nothing was sent.
pub struct Stopping {
    order: Arc<Order>,
    heard: Receiver<Said>,
    sent: Option<Sent>,
    given: Moment,
    done: bool,
}

/// The stops of one window: one at a time. A stop let go of before anything was sent is over at
/// once; one whose signals may still go isn't, whether or not anybody waits for it.
#[derive(Default)]
pub(super) struct One(Mutex<Option<Arc<Order>>>);

impl One {
    /// As `Stopping::begin`, where no other is under way.
    pub fn begin(
        &self,
        given: Moment,
        send: impl FnOnce(&Order) -> Result<Sent, Nothing> + Send + 'static,
        look: impl FnOnce(&[ProcId]) -> After + Send + 'static,
    ) -> Result<Stopping, Nothing> {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // One whose time is over is ended here too: the page may have been shut, and nobody waits
        // for it any more.
        if let Some(order) = last.as_ref() {
            order.retire(given);
        }
        if last.as_ref().is_some_and(|order| order.active()) {
            return Err(Nothing::Busy);
        }
        let stopping = Stopping::begin(given, send, look);
        *last = Some(stopping.order.clone());
        Ok(stopping)
    }
}

/// Says that its sender is through with an order, also where that ends as a panic does.
struct Finish<'a>(&'a Order);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.finish();
    }
}

impl Stopping {
    /// Begins one at `given`, the moment of the answer: `send` sends it, and `look` says how those
    /// that were asked are.
    pub(super) fn begin(
        given: Moment,
        send: impl FnOnce(&Order) -> Result<Sent, Nothing> + Send + 'static,
        look: impl FnOnce(&[ProcId]) -> After + Send + 'static,
    ) -> Self {
        let order = Arc::new(Order::given(given));
        // A window at rest is woken by what's said, and draws it as it comes.
        let (tell, heard) = crate::wake::channel();
        let sends = order.clone();
        let work = move || {
            let sent = {
                let _finish = Finish(&sends);
                send(&sends)
            };
            let asked = sent.as_ref().ok().map(|sent| sent.asked.clone());
            if tell.send(Said::Sent(sent)).is_ok()
                && let Some(asked) = asked
            {
                let _ = tell.send(Said::After(look(&asked)));
            }
        };
        // Where no thread can be had, nobody holds the other end, and that's heard at once.
        let _ = std::thread::Builder::new()
            .name("machine stop".into())
            .spawn(work);
        Self {
            order,
            heard,
            sent: None,
            given,
            done: false,
        }
    }

    /// Whether its thread has said all it will. That holds the order till then, beside this and
    /// the window's `One`.
    #[cfg(test)]
    pub(crate) fn over(&self) -> bool {
        Arc::strong_count(&self.order) <= 2
    }

    /// What came of it, once, by `now`. It never waits.
    pub fn poll(&mut self, now: Moment) -> Option<Came> {
        if self.done {
            return None;
        }
        let came = self.came(now);
        self.done = came.is_some();
        came
    }

    fn came(&mut self, now: Moment) -> Option<Came> {
        loop {
            match self.heard.try_recv() {
                Ok(Said::Sent(Err(why))) => return Some(Came::Nothing(why)),
                Ok(Said::Sent(Ok(sent))) => self.sent = Some(sent),
                Ok(Said::After(after)) => {
                    let sent = self.sent.take()?;
                    return Some(Came::Asked {
                        asked: sent.asked.len(),
                        after,
                        skipped: sent.skipped,
                    });
                }
                Err(TryRecvError::Empty) => break,
                // It's gone. Only an order that can still be taken back, or whose first signal
                // failed, was surely not sent.
                Err(TryRecvError::Disconnected) => {
                    let back = self.sent.is_none() && (self.order.expire() || self.order.failed());
                    return Some(if back {
                        Came::Nothing(Nothing::Refused)
                    } else {
                        Came::Unsure
                    });
                }
            }
        }
        self.order.retire(now);
        if self.sent.is_none() && self.order.late(now) && self.order.expire() {
            return Some(Came::Nothing(Nothing::Late));
        }
        let waited = now.steady.saturating_duration_since(self.given.steady);
        (waited >= SILENT).then(|| {
            if self.order.failed() {
                // The look for why hangs, and nothing went all the same.
                Came::Nothing(Nothing::Refused)
            } else {
                Came::Unsure
            }
        })
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        self.order.expire();
    }
}

impl From<Nothing> for Came {
    fn from(why: Nothing) -> Self {
        Self::Nothing(why)
    }
}

/// The verdict on a job of which all has ended.
const ENDED: &str = "Ended";

impl Came {
    /// The word or two it comes down to. It's said first, as a narrow row cuts the end.
    fn verdict(&self) -> &'static str {
        match self {
            Self::Nothing(_) => "Not sent",
            Self::Unsure => "Not known",
            Self::Asked { after, .. } if after.runs > 0 => "Still runs",
            Self::Asked { after, .. } if after.unknown > 0 => "Not known",
            Self::Asked { skipped: 1.., .. } => "Not all asked",
            Self::Asked { .. } => ENDED,
        }
    }

    /// Whether all of it ended, as far as Cellix can tell: nothing is left for the person to know.
    pub fn plain(&self, containers: bool) -> bool {
        self.verdict() == ENDED && !containers
    }

    /// Whether the job is as it was before: nothing went to it.
    pub fn left_it(&self) -> bool {
        matches!(self, Self::Nothing(why) if *why != Nothing::Ended)
    }

    /// What it came to, of the job called `words` in the workspace `at`.
    pub fn title(&self, words: &str, at: &str) -> String {
        format!("{}: {words}, {at}", self.verdict())
    }

    /// What was seen of it, and no more. `containers` is whether docker or podman was in it.
    pub fn detail(&self, containers: bool) -> String {
        let said = match self {
            Self::Nothing(why) => {
                return match why {
                    Nothing::Ended => {
                        "It had already ended, so nothing was sent. What it started may still run."
                    }
                    Nothing::Changed => "It runs something else now. Press Stop again.",
                    Nothing::Refused => "It can't be told for sure what would end.",
                    Nothing::Late => "This machine couldn't be read in time.",
                    Nothing::Busy => "Another stop is under way.",
                }
                .to_string();
            }
            Self::Unsure => {
                "It may have been asked to stop. What came of it can't be told.".to_string()
            }
            Self::Asked {
                asked,
                after,
                skipped,
            } => {
                let mut said = if after.ended == *asked {
                    match asked {
                        1 => "The process asked has ended.".to_string(),
                        many => format!("The {many} processes asked have ended."),
                    }
                } else {
                    let mut parts = Vec::new();
                    if after.ended > 0 {
                        parts.push(format!("{} ended", after.ended));
                    }
                    if after.runs > 0 {
                        let run = if after.runs == 1 { "runs" } else { "run" };
                        parts.push(format!("{} still {run}", after.runs));
                    }
                    if after.unknown > 0 {
                        parts.push(format!("{} can't be told", after.unknown));
                    }
                    format!("{asked} asked to end: {}.", parts.join(", "))
                };
                match skipped {
                    0 => {}
                    1 => said += " 1 wasn't asked, as it had changed or couldn't be.",
                    many => {
                        said +=
                            &format!(" {many} weren't asked, as they had changed or couldn't be.");
                    }
                }
                said
            }
        };
        if containers {
            said + " A container it started can still run."
        } else {
            said
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};
    use std::time::Instant;

    use super::*;

    fn sent(skipped: usize) -> Sent {
        let id = |pid| ProcId { pid, started: 1 };
        Sent {
            asked: vec![id(7), id(8)],
            skipped,
        }
    }

    const ALL_ENDED: After = After {
        ended: 2,
        runs: 0,
        unknown: 0,
    };

    fn later(at: Moment, by: u64) -> Moment {
        let by = Duration::from_secs(by);
        Moment {
            steady: at.steady + by,
            wall: at.wall + by,
        }
    }

    /// What comes of it at `now`, given a moment to come.
    fn wait_for(stopping: &mut Stopping, now: Moment) -> Came {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(came) = stopping.poll(now) {
                return came;
            }
            assert!(Instant::now() < deadline, "nothing came of it");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// One whose sender does nothing till it's let go on, then says whether it could still take
    /// the order for sending, by a clock that says no time has passed.
    fn hangs(given: Moment) -> (Stopping, Sender<()>, Receiver<bool>) {
        let (go, wait) = channel::<()>();
        let (tell, could) = channel();
        let send = move |order: &Order| {
            let _ = wait.recv();
            let may = order.claim(given);
            let _ = tell.send(may);
            if may { Ok(sent(0)) } else { Err(Nothing::Late) }
        };
        (Stopping::begin(given, send, |_| ALL_ENDED), go, could)
    }

    #[test]
    fn what_came_of_it_is_told_once() {
        let given = Moment::now();
        let send = |order: &Order| {
            assert!(order.claim(Moment::now()));
            Ok(sent(1))
        };
        let mut stopping = Stopping::begin(given, send, |asked| {
            assert_eq!(asked.len(), 2);
            ALL_ENDED
        });
        let came = Came::Asked {
            asked: 2,
            after: ALL_ENDED,
            skipped: 1,
        };
        assert_eq!(wait_for(&mut stopping, given), came);
        assert_eq!(stopping.poll(later(given, 60)), None);
    }

    /// The window says so at five seconds however long its thread hangs, and nothing is sent then.
    #[test]
    fn a_stop_that_hangs_is_taken_back_in_time() {
        let given = Moment::now();
        let (mut stopping, go, could) = hangs(given);
        assert_eq!(stopping.poll(later(given, 4)), None);
        let late = Some(Came::Nothing(Nothing::Late));
        assert_eq!(stopping.poll(later(given, 5)), late);
        assert_eq!(stopping.poll(later(given, 6)), None, "said once");
        go.send(()).unwrap();
        assert!(!could.recv().unwrap(), "it's never sent after that");
    }

    #[test]
    fn a_window_that_goes_takes_its_stop_back() {
        let (stopping, go, could) = hangs(Moment::now());
        drop(stopping);
        go.send(()).unwrap();
        assert!(!could.recv().unwrap());
    }

    /// A signal went and then there's no word: never that nothing was sent.
    #[test]
    fn what_was_sent_is_never_said_not_to_have_been() {
        let given = Moment::now();
        let (go, hold) = channel::<()>();
        let (tell, claimed) = channel();
        let send = move |order: &Order| {
            assert!(order.claim(given));
            tell.send(()).unwrap();
            let _ = hold.recv();
            Ok(sent(0))
        };
        let mut stopping = Stopping::begin(given, send, |_| ALL_ENDED);
        claimed.recv().unwrap();
        assert_eq!(stopping.poll(later(given, 6)), None);
        assert_eq!(stopping.poll(later(given, 20)), Some(Came::Unsure));
        drop(go);

        // Its thread ends as a panic does, with nothing printed: after the claim, and before.
        for (claims, came) in [
            (true, Came::Unsure),
            (false, Came::Nothing(Nothing::Refused)),
        ] {
            let send = move |order: &Order| -> Result<Sent, Nothing> {
                assert!(!claims || order.claim(given));
                std::panic::resume_unwind(Box::new(()));
            };
            let mut stopping = Stopping::begin(given, send, |_| ALL_ENDED);
            assert_eq!(wait_for(&mut stopping, given), came);
        }
    }

    /// Two answers, and a page shut and opened between them: never two that may send.
    #[test]
    fn one_stop_is_under_way_at_a_time() {
        let one = One::default();
        let given = Moment::now();
        let quick = |order: &Order| {
            assert!(order.claim(Moment::now()));
            Ok(sent(0))
        };
        let begin = |send: Box<dyn FnOnce(&Order) -> Result<Sent, Nothing> + Send>| {
            one.begin(given, send, |_| ALL_ENDED)
        };
        // The first hangs before anything was sent: a second isn't begun beside it.
        let (go, wait) = channel::<()>();
        let (tell, could) = channel();
        let first = begin(Box::new(move |order: &Order| {
            let _ = wait.recv();
            let _ = tell.send(order.claim(given));
            Err(Nothing::Late)
        }));
        let first = first.ok().unwrap();
        assert_eq!(begin(Box::new(quick)).err(), Some(Nothing::Busy));
        // Let go of, it can send no more, however long its thread hangs, and another may.
        drop(first);
        let mut second = begin(Box::new(quick)).ok().unwrap();
        go.send(()).unwrap();
        assert!(!could.recv().unwrap(), "the first never sends");
        assert!(matches!(wait_for(&mut second, given), Came::Asked { .. }));

        // One that has begun to send isn't over because the window let go of it.
        let (go, wait) = channel::<()>();
        let (tell, claimed) = channel();
        let third = begin(Box::new(move |order: &Order| {
            tell.send(order.claim(given)).unwrap();
            let _ = wait.recv();
            Ok(sent(0))
        }));
        assert!(claimed.recv().unwrap());
        drop(third);
        assert_eq!(begin(Box::new(quick)).err(), Some(Nothing::Busy));
        go.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while begin(Box::new(quick)).is_err() {
            assert!(Instant::now() < deadline, "it's never over");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn it_says_what_was_seen_and_no_more() {
        let asked = |after, skipped| Came::Asked {
            asked: 2,
            after,
            skipped,
        };
        let some = |ended, runs, unknown| After {
            ended,
            runs,
            unknown,
        };
        for (came, verdict, detail) in [
            (
                asked(ALL_ENDED, 0),
                "Ended",
                "The 2 processes asked have ended.",
            ),
            (
                asked(ALL_ENDED, 1),
                "Not all asked",
                "The 2 processes asked have ended. 1 wasn't asked, as it had changed or couldn't \
                 be.",
            ),
            (
                asked(some(0, 1, 1), 0),
                "Still runs",
                "2 asked to end: 1 still runs, 1 can't be told.",
            ),
            (
                asked(some(1, 0, 1), 0),
                "Not known",
                "2 asked to end: 1 ended, 1 can't be told.",
            ),
            (
                Came::Unsure,
                "Not known",
                "It may have been asked to stop. What came of it can't be told.",
            ),
        ] {
            let title = format!("{verdict}: make, harbor");
            assert_eq!(came.title("make", "harbor"), title);
            assert_eq!(came.detail(false), detail);
            let containers = format!("{detail} A container it started can still run.");
            assert_eq!(came.detail(true), containers);
            assert_eq!(came.plain(false), verdict == "Ended");
            assert!(!came.plain(true) && !came.left_it());
        }
        for why in [
            Nothing::Ended,
            Nothing::Changed,
            Nothing::Refused,
            Nothing::Late,
            Nothing::Busy,
        ] {
            let came = Came::Nothing(why);
            assert_eq!(came.title("make", "harbor"), "Not sent: make, harbor");
            assert!(!came.detail(true).contains("container"));
            assert!(!came.plain(false));
            assert_eq!(came.left_it(), why != Nothing::Ended);
        }
    }
}
