//! What's waiting for the person, in every workspace: an agent asking permission, a plan to
//! review, an agent done with its turn, an answer to a comment, a test run that failed. Each
//! workspace keeps its own list as things happen and drops what's been dealt with. The
//! Notifications tab of the layer above the workspaces (`above`) shows them all, and while
//! Cellix isn't the window in front the new ones become the terminal's own notifications, no
//! more often than `GAP`.

use std::time::{Duration, Instant};

use cellix_render::{Icon, Rgb};

use crate::theme::Theme;

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An agent asks something only the person can answer, such as leave to run a command.
    Permission,
    /// A plan waits for review; the agent waits with it.
    Plan,
    /// An agent finished its turn.
    Finished,
    /// An agent answered one of the person's comments.
    Reply,
    /// A test run failed.
    TestFailed,
}

impl Kind {
    pub(crate) fn icon(self) -> Icon {
        match self {
            Self::Permission => Icon::Question,
            Self::Plan => Icon::ListTask,
            Self::Finished => Icon::CircleCheck,
            Self::Reply => Icon::Comment,
            Self::TestFailed => Icon::CircleX,
        }
    }

    pub(crate) fn colour(self, theme: &Theme) -> Rgb {
        match self {
            Self::Permission => theme.attention,
            Self::Plan | Self::Reply => theme.accent,
            Self::Finished => theme.git_added,
            Self::TestFailed => theme.deleted(),
        }
    }

    /// Whether it waits on the person. An agent asking, a plan to review and an answer to their
    /// comment each hold something up until they look. A finished turn is news they can take
    /// when they like, and so is a failed test run: the agent that ran it works on, and nothing
    /// waits on the person (the person, 11 December 2026: a failed run in an agent's own
    /// background said "needs you" with nothing for them to do).
    pub fn needs_you(self) -> bool {
        !matches!(self, Self::Finished | Self::TestFailed)
    }

    /// What a press on its row does, said on the button the row shows under the pointer.
    pub(crate) fn action(self) -> &'static str {
        match self {
            Self::Permission => "Show Prompt",
            Self::Plan => "Open Plan",
            Self::Finished => "Show Session",
            Self::Reply => "Open Thread",
            Self::TestFailed => "See Failures",
        }
    }
}

/// Where a click on it goes, in its workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An agent's session, by the agent's name.
    Session(String),
    Plan,
    /// A comment, by its number.
    Thread(u32),
    Tests,
}

/// One thing waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub kind: Kind,
    /// Stays the same while it's the same thing, so news about it replaces it.
    pub key: String,
    /// What happened, as a notification says it.
    pub title: String,
    /// Who or where, on a second line.
    pub detail: String,
    pub since: Instant,
    pub target: Target,
}

/// A workspace's list, newest last, and what's new since the notifier last looked.
#[derive(Default)]
pub struct Inbox {
    pub items: Vec<Waiting>,
    fresh: Vec<Waiting>,
}

impl Inbox {
    /// Adds `item`, in place of anything with its key, as news to tell.
    pub fn note(&mut self, item: Waiting) {
        self.items.retain(|w| w.key != item.key);
        self.fresh.retain(|w| w.key != item.key);
        self.fresh.push(item.clone());
        self.items.push(item);
    }

    /// Takes away what's been dealt with, before it's told if it hasn't been yet.
    pub fn drop_key(&mut self, key: &str) {
        self.items.retain(|w| w.key != key);
        self.fresh.retain(|w| w.key != key);
    }

    pub fn drop_kind(&mut self, kind: Kind) {
        self.items.retain(|w| w.kind != kind);
        self.fresh.retain(|w| w.kind != kind);
    }

    /// What's new since this was last asked.
    pub fn take_fresh(&mut self) -> Vec<Waiting> {
        std::mem::take(&mut self.fresh)
    }

    pub fn has(&self, key: &str) -> bool {
        self.items.iter().any(|w| w.key == key)
    }
}

/// How long the terminal is left alone after a notification. What comes meanwhile is told in
/// one when it's over, so a burst is one notification rather than a stack of them.
pub const GAP: Duration = Duration::from_secs(10);

/// Turns news into notifications, at most one per `GAP`.
#[derive(Default)]
pub struct Notifier {
    last: Option<Instant>,
    /// What waits to be told, with the workspace it's in.
    pending: Vec<(String, String)>,
}

impl Notifier {
    pub fn push(&mut self, workspace: &str, what: &str) {
        self.pending.push((workspace.to_string(), what.to_string()));
    }

    /// Whether something waits to be told once the gap since the last is up.
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Forgets what wasn't told yet: the person is back and can see it.
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// The notification to send now, as its title and body, if one is due.
    pub fn due(&mut self, now: Instant) -> Option<(String, String)> {
        if self.pending.is_empty() || self.last.is_some_and(|at| now - at < GAP) {
            return None;
        }
        self.last = Some(now);
        let pending = std::mem::take(&mut self.pending);
        if let [(workspace, what)] = pending.as_slice() {
            return Some((format!("Cellix · {workspace}"), what.clone()));
        }
        let mut places: Vec<&str> = Vec::new();
        for (workspace, _) in &pending {
            if !places.contains(&workspace.as_str()) {
                places.push(workspace);
            }
        }
        let places = match places.as_slice() {
            [one] => one.to_string(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            [] => String::new(),
        };
        Some((
            "Cellix".to_string(),
            format!("{} things waiting in {places}", pending.len()),
        ))
    }
}

/// One row of Notifications: what's waiting, and the workspace it waits in.
#[derive(Clone, Debug)]
pub struct Listed {
    /// The workspace's folder, which a press goes to.
    pub root: std::path::PathBuf,
    /// What the workspace is called.
    pub place: String,
    /// Whether it's the workspace the layer was opened from.
    pub here: bool,
    pub item: Waiting,
}

/// The colour the bell takes for what's listed: the attention colour as soon as anything
/// needs the person, the yellow of what changed while all that waits is news such as a
/// finished turn, and none while nothing waits.
pub fn bell_colour(rows: &[Listed], theme: &Theme) -> Option<Rgb> {
    if rows.iter().any(|row| row.item.kind.needs_you()) {
        Some(theme.attention)
    } else if rows.is_empty() {
        None
    } else {
        Some(theme.git_modified)
    }
}

/// Newest first.
pub fn sorted(mut rows: Vec<Listed>) -> Vec<Listed> {
    rows.sort_by_key(|row| std::cmp::Reverse(row.item.since));
    rows
}

/// How long ago, said briefly.
pub(crate) fn age(since: Instant, now: Instant) -> String {
    let seconds = now.saturating_duration_since(since).as_secs();
    match seconds {
        0..60 => "now".to_string(),
        60..3600 => format!("{} min", seconds / 60),
        3600..86400 => format!("{} h", seconds / 3600),
        _ => format!("{} d", seconds / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str) -> Waiting {
        Waiting {
            kind: Kind::Finished,
            key: key.to_string(),
            title: format!("{key} finished"),
            detail: String::new(),
            since: Instant::now(),
            target: Target::Session(key.to_string()),
        }
    }

    #[test]
    fn news_about_the_same_thing_replaces_it_and_dealt_with_goes() {
        let mut inbox = Inbox::default();
        inbox.note(item("a"));
        inbox.note(item("b"));
        inbox.note(item("a"));
        assert_eq!(inbox.items.len(), 2);
        assert_eq!(inbox.items[1].key, "a", "newest last");
        assert_eq!(inbox.take_fresh().len(), 2);
        assert!(inbox.take_fresh().is_empty(), "told once");
        inbox.note(item("c"));
        inbox.drop_key("c");
        assert!(inbox.take_fresh().is_empty(), "gone before it was told");
        assert!(!inbox.has("c"));
    }

    #[test]
    fn one_notification_per_gap_and_a_burst_becomes_one() {
        let start = Instant::now();
        let mut notifier = Notifier::default();
        assert_eq!(notifier.due(start), None);
        notifier.push("api-server", "Claude Code asks to run sqlx migrate run");
        assert_eq!(
            notifier.due(start),
            Some((
                "Cellix · api-server".to_string(),
                "Claude Code asks to run sqlx migrate run".to_string()
            ))
        );
        notifier.push("infra", "Codex finished");
        notifier.push("paper", "Claude answered your comment");
        notifier.push("infra", "Tests failed");
        assert_eq!(
            notifier.due(start + Duration::from_secs(3)),
            None,
            "too soon"
        );
        assert_eq!(
            notifier.due(start + GAP),
            Some((
                "Cellix".to_string(),
                "3 things waiting in infra and paper".to_string()
            ))
        );
        assert_eq!(notifier.due(start + GAP * 3), None, "nothing left");
        notifier.push("infra", "Codex finished");
        notifier.clear();
        assert_eq!(notifier.due(start + GAP * 4), None, "the person came back");
    }
}
