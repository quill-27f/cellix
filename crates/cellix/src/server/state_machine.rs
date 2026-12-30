//! Machine on the terminal's state route. One reader for this Core, one
//! subscription, outstanding question and answer per connection. The reader
//! keeps the authority to stop a job. No socket or offer comes back from a client.
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use cellix_wire::machine::{Busy, Came, MOST_ROWS, Notice, Press, ProcId, Sample, Stop};
use cellix_wire::state::Change;

use crate::machine::{Moment, Nothing, Stopping, Wanted, Watch};

const CHANGED: &str = "Machine changed. Look again before acting.";
const TOO_BIG: &str = "Too much work to list here.";

#[derive(Default)]
pub(super) struct Monitor {
    watch: Option<Watch>,
    // Keep an opening alive while at least one of its original watchers
    // remains. Closing and reopening in one turn also retires a late read.
    owners: HashSet<(u64, u64)>,
    opening: u64,
    revision: u64,
    latest: Option<(Sample, usize)>,
    /// The one before it, which a press can still name as it crosses the newest.
    earlier: Option<Sample>,
    next_question: u64,
    #[cfg(test)]
    started: Option<fn(u32) -> Option<u64>>,
}

impl std::fmt::Debug for Monitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Monitor")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Monitor {
    #[cfg(test)]
    pub(super) fn feed(&mut self, watch: Watch, started: fn(u32) -> Option<u64>) {
        self.watch = Some(watch);
        self.started = Some(started);
    }

    fn same_process(&self, id: ProcId) -> bool {
        if id.pid == 0 || id.started == 0 {
            return false;
        }
        #[cfg(test)]
        {
            self.started.and_then(|started| started(id.pid)) == Some(id.started)
        }
        #[cfg(not(test))]
        {
            crate::machine::made_up() || crate::hold::started_of(id.pid) == Some(id.started)
        }
    }

    pub(super) fn poll(&mut self, owners: impl Iterator<Item = (u64, u64)>, now: Instant) -> bool {
        let owners: HashSet<_> = owners.collect();
        if owners.is_empty() && self.owners.is_empty() {
            return false;
        }
        let fresh = self.owners.is_disjoint(&owners);
        self.owners = owners;
        if fresh {
            self.latest = None;
            self.earlier = None;
            self.opening += 1;
            // Tests choose their own reader. Never create a live signal sender in one.
            #[cfg(not(test))]
            if !self.owners.is_empty() && self.watch.is_none() {
                self.watch = Watch::start();
            }
        }
        let opening = (!self.owners.is_empty()).then_some(self.opening);
        let read = match &mut self.watch {
            Some(watch) => watch.poll(opening, now),
            None => {
                if opening.is_none() || !fresh {
                    return false;
                }
                #[cfg(debug_assertions)]
                if let Ok(name) = std::env::var("CELLIX_SCENE_MACHINE")
                    && let Some(busy) = crate::machine::scene::readings(&name).pop()
                {
                    self.publish(Ok(busy));
                    return true;
                }
                Some(Err("The reading ended."))
            }
        };
        let Some(read) = read else { return false };
        self.publish(read);
        true
    }

    pub(super) fn publish(&mut self, reading: Result<Busy, &str>) {
        self.revision += 1;
        let mut sample = Sample {
            generation: u64::MAX,
            revision: self.revision,
            reading: reading.map_err(str::to_owned),
        };
        // Measure once, with the largest generation's encoded width.
        let cost = sample.cost().unwrap_or_else(|| {
            sample.reading = Err(TOO_BIG.into());
            sample.cost().expect("a short failure fits")
        });
        let last = self.latest.replace((sample, cost));
        self.earlier = last.map(|(sample, _)| sample);
    }

    /// The newest reading, where it could be read.
    fn now(&self) -> Option<&Busy> {
        self.latest.as_ref()?.0.reading.as_ref().ok()
    }

    /// The reading of that revision: the newest, or the one before it.
    fn reading(&self, revision: u64) -> Option<&Busy> {
        (self.latest.iter().map(|(sample, _)| sample))
            .chain(&self.earlier)
            .find(|sample| sample.revision == revision)?
            .reading
            .as_ref()
            .ok()
    }

    /// What Stop would end of that job as things are now, where it still runs.
    fn offered(&self, id: ProcId) -> Option<Offer> {
        Offer::of(self.now()?, id).filter(|_| self.same_process(id))
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Offer {
    folder: PathBuf,
    socket: PathBuf,
    id: ProcId,
    offer: u64,
}

impl Offer {
    fn of(busy: &Busy, id: ProcId) -> Option<Self> {
        for w in &busy.workspaces {
            for held in &w.sessions {
                if let Some(job) = held.jobs.iter().find(|job| job.id == id) {
                    let Some(Stop::Ends(ends)) = &job.stop else {
                        return None;
                    };
                    return job.stops.then(|| Self {
                        folder: w.folder.clone(),
                        socket: held.socket.clone(),
                        id,
                        offer: ends.offer,
                    });
                }
            }
        }
        None
    }
}

#[derive(Default)]
pub(super) struct Subscription {
    generation: u64,
    sent: u64,
    /// The reading sent before that one: a press made on it can cross the newest.
    before: u64,
    owed: bool,
    question: Option<(u64, Offer)>,
    reply: Option<Notice>,
    stopping: Option<(u64, Stopping)>,
    stopped: Option<Notice>,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Machine")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl Subscription {
    pub(super) fn watching(&self) -> Option<u64> {
        (self.generation != 0).then_some(self.generation)
    }

    pub(super) fn reset(&mut self) {
        self.sent = 0;
        self.before = 0;
        self.reply = None;
        self.question = None;
        self.owed = self.generation != 0;
    }

    pub(super) fn owed(&self) -> bool {
        self.owed || self.reply.is_some() || self.stopped.is_some()
    }

    pub(super) fn poll_stop(&mut self) -> bool {
        let Some((question, stop)) = &mut self.stopping else {
            return false;
        };
        let Some(came) = stop.poll(Moment::now()) else {
            return false;
        };
        let mut report = Notice::Stopped {
            question: *question,
            came,
        };
        if report.cost().is_none() {
            report = Notice::Stopped {
                question: *question,
                came: Came::Unsure,
            };
        }
        self.stopped = Some(report);
        self.stopping = None;
        true
    }

    pub(super) fn changes(
        &mut self,
        monitor: &Monitor,
        changes: &mut Vec<Change>,
        budget: &mut usize,
    ) {
        self.owed = false;
        // A stop already answered is reported even after the layer closes.
        let pending = if self.stopped.is_some() {
            &mut self.stopped
        } else {
            &mut self.reply
        };
        if let Some(notice) = pending.as_ref()
            && let Some(cost) = notice.cost()
            && cost <= *budget
        {
            *budget -= cost;
            changes.push(Change::MachineReply(pending.take().unwrap()));
        }
        if self.generation == 0 {
            return;
        }
        let Some((sample, cost)) = monitor
            .latest
            .as_ref()
            .filter(|(s, _)| s.revision != self.sent)
        else {
            return;
        };
        if *cost > *budget {
            self.owed = true;
            return;
        }
        *budget -= *cost;
        let mut sample = sample.clone();
        sample.generation = self.generation;
        self.before = std::mem::replace(&mut self.sent, sample.revision);
        changes.push(Change::Machine(Box::new(sample)));
    }

    /// The reading a press was made on and the newest, where this window can have pressed on
    /// it: the last it was sent, or the one before, whose press crossed the last on its way.
    /// What was pressed is then compared in both, not all there is on the page.
    fn current<'a>(
        &self,
        monitor: &'a Monitor,
        revision: u64,
    ) -> Result<(&'a Busy, &'a Busy), &'static str> {
        if self.generation == 0
            || revision == 0
            || ![self.sent, self.before].contains(&revision)
            || self.reply.is_some()
        {
            return Err(CHANGED);
        }
        (monitor.reading(revision))
            .zip(monitor.now())
            .ok_or(CHANGED)
    }

    pub(super) fn press(
        &mut self,
        monitor: &mut Monitor,
        press: Press,
    ) -> Result<(), &'static str> {
        let generation = self.generation;
        match press {
            Press::Watch {
                generation: new,
                rows,
            } => {
                if new == 0 || !(rows == 0 && generation == new || rows as usize == MOST_ROWS) {
                    return Err("Invalid Machine watch");
                }
                self.generation = if rows == 0 { 0 } else { new };
                self.reset();
            }
            Press::Go { revision, session } => {
                let (seen, now) = self.current(monitor, revision)?;
                let pressed = sessions(seen).nth(session as usize).ok_or(CHANGED)?;
                if !sessions(now).any(|here| here == pressed) {
                    return Err(CHANGED);
                }
                self.reply = Some(Notice::Go {
                    generation,
                    revision,
                    session,
                });
            }
            Press::Ask { revision, id } => {
                let (seen, _) = self.current(monitor, revision)?;
                let offer = monitor.offered(id).ok_or(CHANGED)?;
                if Offer::of(seen, id).as_ref() != Some(&offer) {
                    return Err(CHANGED);
                }
                monitor.next_question += 1;
                let question = monitor.next_question;
                self.question = Some((question, offer));
                self.reply = Some(Notice::Asked {
                    generation,
                    revision,
                    id,
                    question,
                });
            }
            Press::Answer { question, stop } => {
                if self.reply.is_some()
                    || !self.question.as_ref().is_some_and(|(q, _)| *q == question)
                {
                    return Err(CHANGED);
                }
                let (_, offer) = self.question.take().unwrap();
                if !stop {
                    return Ok(());
                }
                if self.stopping.is_some() || self.stopped.is_some() {
                    return Err("Another stop is under way");
                }
                // Compare owner, pid, start time and the complete original offer.
                // Watch::stop then rediscovers the job and applies the same host,
                // executable and per-process checks as a frame, before sending.
                if monitor.offered(offer.id).as_ref() != Some(&offer) {
                    self.stopped = Some(Notice::Stopped {
                        question,
                        came: Came::Nothing(Nothing::Changed),
                    });
                    return Err(CHANGED);
                }
                let wanted = Wanted {
                    socket: offer.socket,
                    id: offer.id,
                    offer: offer.offer,
                };
                match monitor
                    .watch
                    .as_ref()
                    .ok_or(Nothing::Refused)
                    .and_then(|watch| watch.stop(wanted))
                {
                    Ok(stop) => self.stopping = Some((question, stop)),
                    Err(why) => {
                        self.stopped = Some(Notice::Stopped {
                            question,
                            came: why.into(),
                        })
                    }
                }
            }
        }
        Ok(())
    }
}

/// Each session of a reading, in the order its rows are in, by what tells it from any other.
fn sessions(busy: &Busy) -> impl Iterator<Item = (&PathBuf, &PathBuf)> {
    (busy.workspaces.iter()).flat_map(|w| w.sessions.iter().map(move |h| (&w.folder, &h.socket)))
}
