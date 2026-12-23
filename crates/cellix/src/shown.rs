//! Since when what a window shows has stood on its screen where the person sees it, by the
//! window's own clock.

use std::time::Instant;

/// What a window times of what it shows: a dialog's placement (`Frame::dialog`), and what
/// else must have been seen before an input may act on it. It stands seen from the first look
/// for input after the presenting that put it on the screen in view finds none waiting, so
/// input typed before it showed, read late because the loop was held up writing, never counts
/// its time (claude-5 on #138, f). It stops when the window hides it, covers it, resizes or goes
/// behind another window, so time hidden never counts (Codex's review of bde23a36, 1), and an
/// input is timed by when it was read from the system, not when it's sent (2). Local and remote
/// workspaces keep the same clock (4).
#[derive(Debug)]
pub(crate) struct Shown<K> {
    standing: Option<(K, Instant)>,
    /// Presented, and not yet seen: no look since found no input waiting.
    waiting: Option<K>,
    /// When the input being dispatched was read, where the loop says.
    read: Option<Instant>,
}

impl<K> Default for Shown<K> {
    fn default() -> Self {
        Self {
            standing: None,
            waiting: None,
            read: None,
        }
    }
}

impl<K: Copy + PartialEq> Shown<K> {
    /// The screen just presented shows `mark`, in view: what already stood keeps its time,
    /// and one new to the screen stands once a look finds no input waiting (`quiet`). None: it
    /// shows nothing timed.
    pub(crate) fn presented(&mut self, mark: Option<K>) {
        let Some(mark) = mark else {
            self.unseen();
            return;
        };
        if self.standing.is_some_and(|(standing, _)| standing == mark) {
            return;
        }
        self.standing = None;
        self.waiting = Some(mark);
    }

    /// A look for input after the presenting found none waiting: what it presented stands
    /// seen from `now`.
    pub(crate) fn quiet(&mut self, now: Instant) {
        if let Some(mark) = self.waiting.take() {
            self.standing = Some((mark, now));
        }
    }

    /// Whether it times anything now, standing or waiting to.
    pub(crate) fn timing(&self) -> bool {
        self.standing.is_some() || self.waiting.is_some()
    }

    /// Nothing of it stands seen now: hidden, covered, behind or resized.
    pub(crate) fn unseen(&mut self) {
        self.standing = None;
        self.waiting = None;
    }

    /// The input about to be dispatched was read at `at`; none, just now.
    pub(crate) fn reading(&mut self, at: Option<Instant>) {
        self.read = at;
    }

    /// What stood seen as the input being dispatched was read, and for how long then, in
    /// milliseconds (`ClientMsg::Seen`): none if it wasn't yet.
    pub(crate) fn seen(&self, now: Instant) -> Option<(K, u32)> {
        let (mark, since) = self.standing?;
        let read = self.read.unwrap_or(now);
        if read < since {
            return None;
        }
        let ms = read.saturating_duration_since(since).as_millis();
        Some((mark, u32::try_from(ms).unwrap_or(u32::MAX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn what_stands_keeps_its_time_until_it_is_hidden_or_changes() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut shown = Shown::default();
        assert_eq!(shown.seen(start), None);
        shown.presented(Some(7));
        assert_eq!(shown.seen(at(500)), None, "not seen before a quiet look");
        shown.quiet(at(100));
        shown.presented(Some(7));
        assert_eq!(shown.seen(at(450)), Some((7, 350)));
        // Read at 300, sent at 900: timed by the read.
        shown.reading(Some(at(300)));
        assert_eq!(shown.seen(at(900)), Some((7, 200)));
        // Read before it stood: not seen at all.
        shown.reading(Some(at(50)));
        assert_eq!(shown.seen(at(900)), None);
        shown.reading(None);
        shown.presented(Some(8));
        shown.quiet(at(400));
        assert_eq!(shown.seen(at(450)), Some((8, 50)));
        shown.unseen();
        shown.quiet(at(500));
        assert_eq!(
            shown.seen(at(900)),
            None,
            "a quiet look shows nothing hidden"
        );
        shown.presented(None);
        assert_eq!(shown.seen(at(1200)), None);
    }
}
