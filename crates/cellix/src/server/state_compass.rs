//! Compass on the state route (1.32): a window that reads it is sent what this workspace's
//! Compass read and is doing, whole, first in its snapshot and again whenever it changed, and
//! its presses act on `COMPASS`. A window below 1.32 is never sent it, and its presses are
//! refused.
//!
//! What Compass holds is read again at most every `LOOK`, and after each press, rather than
//! on every batch: projects are read off a thread every few seconds, so a window is no later
//! than that, and a batch isn't held up by copying every project to see whether one changed.

use std::time::{Duration, Instant};

use cellix_review::compass::Shown;
use cellix_wire::state::{Change, Object};

use crate::App;

/// How often what Compass holds is looked at again for a window.
const LOOK: Duration = Duration::from_millis(250);

/// What a state window was sent of Compass.
#[derive(Debug, Default)]
pub(crate) struct CompassLink {
    on: bool,
    sent: Option<Shown>,
    looked: Option<Instant>,
}

impl CompassLink {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Compass, whole, for a snapshot.
    pub fn object(&mut self, app: &App, now: Instant) -> Option<Object> {
        if !self.on {
            return None;
        }
        let shown = app.state_compass();
        self.sent = Some(shown.clone());
        self.looked = Some(now);
        Some(Object::Compass(Box::new(shown)))
    }

    /// Compass, whole, when it changed since it was last sent.
    pub fn change(&mut self, app: &App, now: Instant) -> Option<Change> {
        if !self.on || self.looked.is_some_and(|at| now.duration_since(at) < LOOK) {
            return None;
        }
        self.looked = Some(now);
        let shown = app.state_compass();
        if self.sent.as_ref() == Some(&shown) {
            return None;
        }
        self.sent = Some(shown.clone());
        Some(Change::Compass(Box::new(shown)))
    }

    /// A press was taken: what it changed goes in the next batch.
    pub fn pressed(&mut self) {
        self.looked = None;
    }
}
