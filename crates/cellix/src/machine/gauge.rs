//! The machine's totals for the sign in the bottom bar, which stands whether the page is up or
//! not: read by whoever draws the bar, and no process with them.

use std::time::{Duration, Instant};

use super::{Machine, Steady, Totals, system};

const EVERY: Duration = Duration::from_secs(30);

/// Reads the totals again and again. That's a few numbers the system has ready, so it's done
/// where it's asked for; the disk isn't among them, since a folder on another machine can hang.
pub struct Gauge {
    read: fn() -> Totals,
    before: Option<Totals>,
    last: Option<Instant>,
    steady: Steady,
}

impl Default for Gauge {
    fn default() -> Self {
        Self::by(system::totals)
    }
}

impl Gauge {
    pub(crate) fn by(read: fn() -> Totals) -> Self {
        Self {
            read,
            before: None,
            last: None,
            steady: Steady::default(),
        }
    }

    /// The machine as a whole, where it's due at `now`: at once the first time, then every 30
    /// seconds. Memory is said to run short once two in a row say so.
    pub fn poll(&mut self, now: Instant) -> Option<Machine> {
        if (self.last).is_some_and(|last| now.saturating_duration_since(last) < EVERY) {
            return None;
        }
        self.last = Some(now);
        let totals = (self.read)();
        let mut machine = totals.since(self.before.as_ref(), None);
        machine.short = self.steady.take(totals.short());
        self.before = Some(totals);
        Some(machine)
    }
}
