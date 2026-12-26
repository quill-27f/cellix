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
    /// An agent's context is nearly full, so it compacts soon and forgets what it summarises
    /// away; or it's compacting now.
    Context,
    /// Compass has something for the person in a tracked project: a decision left open, an
    /// agent's note of a change of plan to confirm, a catch-up's notes to review. It isn't in
    /// any workspace's own list: every list of what waits gets it from Compass (`listed`).
    Compass,
    /// Two agents meet on a port: one listens where the other wants to. Said before it shows
    /// as a strange failure.
    Clash,
    /// An agent asks the person a question to answer, not leave to do something: Claude
    /// Code's AskUserQuestion (#127).
    Question,
}

impl Kind {
    /// What it wants from the person, which says how it looks everywhere (#127).
    pub(crate) fn want(self) -> cellix_components::want::Want {
        use cellix_components::want::Want;
        match self {
            Self::Permission | Self::Plan => Want::Approval,
            // A decision is the person's to answer.
            Self::Question | Self::Compass => Want::Question,
            Self::Clash => Want::Notice,
            Self::TestFailed => Want::Failed,
            Self::Finished | Self::Reply | Self::Context => Want::Done,
        }
    }

    /// Its shape: what it wants's.
    pub(crate) fn icon(self) -> Icon {
        self.want().icon()
    }

    /// Its colour: what it wants's.
    pub(crate) fn colour(self, theme: &Theme) -> Rgb {
        self.want().colour(theme)
    }

    /// Whether it waits on the person: something stands still until they act. An agent asking
    /// and a plan to review do; so does what Compass has, a decision only they can take, which
    /// no agent waits on and is never in a workspace's own list, so the bar's "An agent needs
    /// you" never counts it. The rest is news they can take when they like: a finished turn, a
    /// failed test run (the person, 11 December 2026), an answer to their comment and a port two
    /// agents want (24 December: "there is no action for me to take for these things").
    pub fn needs_you(self) -> bool {
        self.want().needs_you()
    }

    /// What a press on its row does, said on the button the row shows under the pointer.
    pub(crate) fn action(self) -> &'static str {
        match self {
            // Its question is in its tab, the one that asked, and is answered there.
            Self::Permission | Self::Question => "Go to Tab",
            Self::Plan => "Open Plan",
            Self::Finished => "Show Session",
            Self::Reply => "Open Thread",
            Self::TestFailed => "See Failures",
            Self::Context => "Go to Tab",
            Self::Compass => "Open in Compass",
            // The one to change is the newcomer's, in its tab.
            Self::Clash => "Go to Tab",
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
    /// The project's page in Compass; the row's folder is the project's.
    Compass,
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
    /// Which time it was noted, no two the same: a turn that finishes again in the same words
    /// is another, and a press on the row the window showed for the first lets go of that one
    /// alone (codex-106's review of 0.39.2, 8). The inbox gives it as it notes the item; 0 is
    /// one not yet noted.
    pub occurrence: u64,
}

impl Waiting {
    /// What a press on its row does, as the row's button says.
    pub(crate) fn action(&self) -> &'static str {
        let unknown = matches!(&self.target, Target::Session(name) if name.is_empty());
        cellix_wire::InboxItem::pressed(&self.key, unknown).unwrap_or(self.kind.action())
    }

    /// What it wants of the person: its kind's, or a note's where its key says it's one.
    pub(crate) fn want(&self) -> cellix_components::want::Want {
        match cellix_wire::InboxItem::is_note(&self.key) {
            true => cellix_components::want::Want::Notice,
            false => self.kind.want(),
        }
    }

    /// Whether Clear finished takes it: news, but no note, which the person dismisses.
    pub(crate) fn clears(&self) -> bool {
        !self.kind.needs_you() && !cellix_wire::InboxItem::is_note(&self.key)
    }
}

/// A new occurrence: counted up from when this process began, so one from an earlier server
/// on the folder never names one of this one's. Never 0.
pub fn occurrence() -> u64 {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: OnceLock<AtomicU64> = OnceLock::new();
    let next = NEXT.get_or_init(|| {
        let began = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX >> 1));
        AtomicU64::new(began.max(1))
    });
    next.fetch_add(1, Ordering::Relaxed)
}

/// A workspace's list, newest last, and what's new since the notifier last looked.
#[derive(Default)]
pub struct Inbox {
    pub items: Vec<Waiting>,
    fresh: Vec<Waiting>,
    /// What was sent to a window and isn't known to have been written yet. It's kept as what's
    /// new is, renewed and let go of alike, and is new again if it surely never went (#411).
    sent: Vec<(Waiting, cellix_wire::Receipt)>,
    /// Asks the person let go of with the row's ×, by their key, while their agent still asks:
    /// kept out until it stops asking, so the list made square with the agents doesn't bring
    /// them back. Each is the question itself: another one under the same key is new.
    let_go: std::collections::HashMap<String, Vec<LetGo>>,
    /// Which of its agent's workers asks what waits under a key, where it's one of them.
    askers: std::collections::HashMap<String, String>,
    /// The tab what waits under a key came from, by what names it while it runs
    /// (`Session::tab_key`), told as it's noted: an agent's name is no proof of its tab (#365).
    tabs: std::collections::HashMap<String, String>,
}

/// A question the person let go of: who asked it, a worker of the agent or the agent itself,
/// which time it was noted, and its words. Its owner's occurrence names it where that owner
/// counts its changes itself (#172).
#[derive(Clone, Debug, PartialEq, Eq)]
struct LetGo {
    by: Option<String>,
    occurrence: u64,
    kind: Kind,
    title: String,
    detail: String,
}

impl LetGo {
    /// Whether it's `item`, asked by `by`: by its occurrence where its owner counts its
    /// changes, else by its words.
    fn is(&self, by: Option<&str>, item: &Waiting) -> bool {
        self.by.as_deref() == by
            && if item.occurrence == 0 {
                (self.kind, &self.title, &self.detail) == (item.kind, &item.title, &item.detail)
            } else {
                self.occurrence == item.occurrence
            }
    }
}

impl Inbox {
    /// Lets go of what's under `key` at the person's word.
    pub fn dismiss(&mut self, key: &str) {
        if key.starts_with("ask:")
            && let Some(item) = self.items.iter().find(|w| w.key == key)
        {
            let asked = LetGo {
                by: self.askers.get(key).cloned(),
                occurrence: item.occurrence,
                kind: item.kind,
                title: item.title.clone(),
                detail: item.detail.clone(),
            };
            self.let_go.entry(key.to_string()).or_default().push(asked);
        }
        self.drop_key(key);
    }

    /// Whether `item`, asked by `by`, is a question the person let go of, said again while it
    /// stands. Two workers asking the same words are two questions.
    pub fn was_let_go(&self, by: Option<&str>, item: &Waiting) -> bool {
        (self.let_go.get(&item.key).into_iter().flatten()).any(|asked| asked.is(by, item))
    }

    /// Of the questions let go of under `key`, keeps those still asked, which `standing` has
    /// with who asks each. Once over, the same one asked again is new.
    pub fn keep_let_go(&mut self, key: &str, standing: &[(Option<String>, Waiting)]) {
        if let Some(asked) = self.let_go.get_mut(key) {
            asked.retain(|asked| (standing.iter()).any(|(by, item)| asked.is(by.as_deref(), item)));
            if asked.is_empty() {
                self.let_go.remove(key);
            }
        }
    }

    /// Says who asks what waits under `key`: a worker of its agent, or the agent itself.
    pub fn asked_by(&mut self, key: &str, by: Option<String>) {
        match by {
            Some(by) => self.askers.insert(key.to_string(), by),
            None => self.askers.remove(key),
        };
    }

    /// The keys questions were let go of under.
    pub fn let_go_keys(&self) -> Vec<String> {
        self.let_go.keys().cloned().collect()
    }

    /// What asked under `key` asks no more.
    pub fn ask_over(&mut self, key: &str) {
        self.drop_key(key);
        self.let_go.remove(key);
        self.askers.remove(key);
    }

    /// Says which tab what's just been noted under `key` came from, or that it isn't known: said
    /// after each `note`, which forgets the last one's.
    pub fn remember_tab(&mut self, key: &str, tab: Option<String>) {
        let items = &self.items;
        self.tabs.retain(|k, _| items.iter().any(|w| w.key == *k));
        match tab {
            Some(tab) => self.tabs.insert(key.to_string(), tab),
            None => self.tabs.remove(key),
        };
    }

    /// The tab what waits under `key` came from, where that was known as it was noted.
    pub fn tab_of(&self, key: &str) -> Option<&str> {
        self.tabs.get(key).map(String::as_str)
    }

    /// Whether a tab was ever known for what waits under `key`: told as it was noted, or named
    /// by the key itself.
    pub fn had_tab(&self, key: &str) -> bool {
        let names = [
            "context:",
            "ask:tab:",
            cellix_wire::InboxItem::STOPPED_SINCE,
        ];
        let program = |kind: &str| {
            let about = key.strip_prefix(kind);
            about.is_some_and(|about| about.starts_with(crate::program::SESSION))
        };
        self.tabs.contains_key(key)
            || names.iter().any(|kind| key.starts_with(kind))
            || ["ask:", "done:", "compacting:"].into_iter().any(program)
    }

    /// Adds `item`, in place of anything with its key, as news to tell.
    /// An item that comes with an occurrence keeps it: its owner gave it, for a request whose
    /// every change it counts itself (#172).
    pub fn note(&mut self, mut item: Waiting) {
        if item.occurrence == 0 {
            item.occurrence = occurrence();
        }
        self.tabs.remove(&item.key);
        self.items.retain(|w| w.key != item.key);
        self.untell(|w| w.key == item.key);
        self.fresh.push(item.clone());
        self.items.push(item);
    }

    /// Repeated hooks and the details of a reattached tab's waiting mark
    /// are still the same question. Refresh a queued notice in place. The same words from
    /// another asker, `by`, are another question.
    pub fn note_question(&mut self, mut item: Waiting, tab: Option<&str>, by: Option<String>) {
        let asked_before = self.askers.get(&item.key).cloned();
        let same_asker = asked_before == by;
        self.asked_by(&item.key, by);
        if let Some(prior) = self
            .items
            .iter_mut()
            .find(|row| row.key == item.key || Some(row.key.as_str()) == tab)
        {
            item.since = prior.since;
            // The same question asked again is the one shown; said otherwise, it's another.
            // So a Dismiss on its way for the one shown can't land on another worker's.
            let same = same_asker
                && (prior.kind, &prior.title, &prior.detail)
                    == (item.kind, &item.title, &item.detail);
            // An owner that counts its request's changes itself gives the occurrence, which
            // stands whatever the words (#172).
            item.occurrence = if item.occurrence != 0 {
                item.occurrence
            } else if same && prior.occurrence != 0 {
                prior.occurrence
            } else {
                occurrence()
            };
            let sent = self.sent.iter_mut().map(|(row, _)| row);
            for queued in (self.fresh.iter_mut().chain(sent)).filter(|row| row.key == prior.key) {
                *queued = item.clone();
            }
            *prior = item;
        } else {
            self.note(item);
        }
    }

    /// Gives what waits under `key` the occurrence `to`, as its owner renews it when the request
    /// changes in what an answer would allow, while its row reads the same (#172).
    pub fn renew(&mut self, key: &str, to: u64) {
        let sent = self.sent.iter_mut().map(|(item, _)| item);
        for item in (self.items.iter_mut())
            .chain(self.fresh.iter_mut())
            .chain(sent)
        {
            if item.key == key {
                item.occurrence = to;
            }
        }
    }

    /// Takes away what's been dealt with, before it's told if it hasn't been yet.
    pub fn drop_key(&mut self, key: &str) {
        self.items.retain(|w| w.key != key);
        self.untell(|w| w.key == key);
    }

    /// Clear finished: lets go of all that's news, and keeps what needs the person.
    pub fn clear_finished(&mut self) {
        self.items.retain(|w| !w.clears());
        self.untell(Waiting::clears);
    }

    /// Lets go of what's under `key` at the person's word, only while it's the `occurrence`
    /// the window showed. Says whether it was.
    pub fn dismiss_shown(&mut self, key: &str, occurrence: u64) -> bool {
        let shown = self
            .items
            .iter()
            .any(|w| w.key == key && w.occurrence == occurrence);
        if shown {
            self.dismiss(key);
        }
        shown
    }

    /// Clear finished, of what the window showed: lets go of each of `shown` that's still the
    /// occurrence shown and news, and says how many news items it left, come since or unshown.
    pub fn clear_shown(&mut self, shown: &[(String, u64)]) -> usize {
        let cleared = |w: &Waiting| {
            w.clears()
                && (shown.iter())
                    .any(|(key, occurrence)| *key == w.key && *occurrence == w.occurrence)
        };
        let gone: Vec<String> = (self.items.iter())
            .filter(|w| cleared(w))
            .map(|w| w.key.clone())
            .collect();
        self.items.retain(|w| !gone.contains(&w.key));
        self.untell(|w| gone.contains(&w.key));
        self.items.iter().filter(|w| w.clears()).count()
    }

    pub fn drop_kind(&mut self, kind: Kind) {
        self.items.retain(|w| w.kind != kind);
        self.untell(|w| w.kind == kind);
    }

    /// Nobody is told any more of what `is` names, nor told again.
    fn untell(&mut self, is: impl Fn(&Waiting) -> bool) {
        self.fresh.retain(|w| !is(w));
        self.sent.retain(|(w, _)| !is(w));
    }

    /// `item` was sent to a window: if that surely never went, it's new again.
    pub fn sent(&mut self, item: Waiting, receipt: cellix_wire::Receipt) {
        self.sent.push((item, receipt));
    }

    /// What's new since this was last asked, first what was sent to a window and never went.
    pub fn take_fresh(&mut self) -> Vec<Waiting> {
        use cellix_wire::Went;
        let mut fresh = Vec::new();
        self.sent.retain(|(item, receipt)| match receipt.went() {
            Went::Waiting => true,
            Went::Written => false,
            Went::Failed => {
                fresh.push(item.clone());
                false
            }
        });
        fresh.append(&mut self.fresh);
        fresh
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
    /// What waits to be told, with the workspace it's in and whether it needs the person.
    pending: Vec<(String, String, bool)>,
}

impl Notifier {
    /// News, which needs nothing of the person.
    #[cfg(test)]
    pub fn push(&mut self, workspace: &str, what: &str) {
        self.push_kind(workspace, what, false);
    }

    /// Tells `what`, which needs the person where `needs`: a burst leads with the newest of
    /// those, so what's asked is said and not only how much came.
    pub fn push_kind(&mut self, workspace: &str, what: &str, needs: bool) {
        (self.pending).push((workspace.to_string(), what.to_string(), needs));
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
        if let [(workspace, what, _)] = pending.as_slice() {
            return Some((format!("Cellix · {workspace}"), what.clone()));
        }
        let places = |rows: &[&(String, String, bool)]| {
            let mut places: Vec<&str> = Vec::new();
            for (workspace, _, _) in rows {
                if !places.contains(&workspace.as_str()) {
                    places.push(workspace);
                }
            }
            match places.as_slice() {
                [one] => one.to_string(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
                [] => String::new(),
            }
        };
        // What needs the person leads, said in full, with the rest counted after it.
        if let Some(lead) = pending.iter().rposition(|(_, _, needs)| *needs) {
            let (workspace, what, _) = &pending[lead];
            let rest: Vec<&(String, String, bool)> = (pending.iter().enumerate())
                .filter(|(i, _)| *i != lead)
                .map(|(_, row)| row)
                .collect();
            let more = match rest.len() {
                1 => format!("1 more in {}", places(&rest)),
                n => format!("{n} more in {}", places(&rest)),
            };
            return Some((format!("Cellix · {workspace}"), format!("{what} · {more}")));
        }
        let all: Vec<&(String, String, bool)> = pending.iter().collect();
        Some((
            "Cellix".to_string(),
            format!("{} things waiting in {}", pending.len(), places(&all)),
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
    /// Whether it's the question Cellix itself is asking there, one agent's leave to start
    /// another, which Allow and Deny on its row answer. What an agent asks in its own dialog
    /// is answered there, and its row goes to its tab.
    pub answerable: bool,
    /// The request, where its row may answer it from a list (#172): empty, it answers nothing.
    pub asked: Asked,
    pub item: Waiting,
}

/// A request as a row answers it (#172): its words as its card shows them, and what it offers.
/// No words, and Allow isn't taken from a list; nothing offered, and no button is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub words: Vec<String>,
    pub allow_once: bool,
    pub reject_once: bool,
}

impl Asked {
    /// Whether a row may answer it at all.
    pub fn answers(&self) -> bool {
        self.allow_once || self.reject_once
    }

    /// What a row was drawn from, as both ends make it (`cellix_wire::InboxItem::shown`).
    pub fn shown(&self) -> u64 {
        cellix_wire::shown(&self.words, self.allow_once, self.reject_once)
    }
}

/// The most a request's words may be and still be sent to a list: past this its row offers
/// Go to Tab and, where offered, Deny (#172).
pub const ASKED_LINES: usize = 16;
pub const ASKED_BYTES: usize = 2048;

/// A request's words for a list, as given a line each: none where a line holds a line break,
/// past `ASKED_LINES` or past `ASKED_BYTES` (codex-106 on 6aaa16f3, 5).
pub fn asked_lines(lines: Vec<String>) -> Vec<String> {
    let bytes: usize = lines.iter().map(String::len).sum();
    let broken = lines.iter().any(|line| line.contains(['\n', '\r']));
    if broken || lines.len() > ASKED_LINES || bytes > ASKED_BYTES {
        return Vec::new();
    }
    lines
}

/// The colour the bell takes for what's listed: the attention colour as soon as anything
/// needs the person, the news colour while all that waits is news such as a finished turn,
/// and none while nothing waits.
pub fn bell_colour(rows: &[Listed], theme: &Theme) -> Option<Rgb> {
    if rows.iter().any(|row| row.item.kind.needs_you()) {
        Some(theme.attention)
    } else if rows.is_empty() {
        None
    } else {
        Some(theme.news())
    }
}

/// The one number every count of what waits shows: the bell, the Notifications tab, the
/// workspace's tile and the bar's "An agent needs you". While anything needs the person it's
/// how many things do, in the attention colour; while all that waits is news, how much news.
/// The bell counted every row while the bar counted what needed the person, so beside "An
/// agent needs you (1)" the bell said 2, and Notifications 3 (to-do 65).
pub fn count(rows: &[Listed]) -> usize {
    let needing = rows.iter().filter(|row| row.item.kind.needs_you()).count();
    if needing > 0 { needing } else { rows.len() }
}

/// What the person is told when what a row opens has gone: answered, or no longer asked.
pub const GONE: &str = "That request is gone: it was answered or withdrawn.";

/// What the person is told when the agent's tab a row opens has closed since: the side pane
/// lists the agents instead.
pub const TAB_GONE: &str = "Its agent's tab has closed since: the agents are listed instead";

/// What they're told where it was never known which tab a row came from.
pub const TAB_UNKNOWN: &str =
    "Which tab it came from isn't known here: the agents are listed instead";

/// What they're told where an agent's wish to start another has no tab to bring forward: its
/// card asks, whichever tab is in front.
pub const ASKED_IN_CARD: &str = "Allow or deny it in its card here";

/// Between a row's key and the request it stands for, in the key a row carries (0.39.2).
pub const REQUEST: char = '\u{1f}';

/// A key as a row carried it back: the inbox's own key, and the request it named, if any.
pub fn split_request(listed: &str) -> (&str, Option<&str>) {
    match listed.split_once(REQUEST) {
        Some((key, request)) => (key, Some(request)),
        None => (listed, None),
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
            occurrence: 0,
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

    /// What was sent and surely never went is new again as it stands now: renewed, or said
    /// anew by its agent, and not once it's dealt with (#411).
    #[test]
    fn what_never_went_is_new_again_as_it_stands() {
        use cellix_wire::{Receipt, Went};
        let send = |inbox: &mut Inbox| {
            let receipt = Receipt::new(Went::Waiting);
            for item in inbox.take_fresh() {
                inbox.sent(item, receipt.clone());
            }
            receipt
        };
        let mut inbox = Inbox::default();
        inbox.note(item("a"));
        inbox.note(item("b"));
        inbox.note(item("c"));
        let receipt = send(&mut inbox);
        assert!(inbox.take_fresh().is_empty(), "nothing is known of it yet");
        inbox.renew("a", 77);
        let mut other = item("b");
        other.title = "b asks another thing".into();
        inbox.note_question(other, None, None);
        inbox.drop_key("c");
        assert!(inbox.take_fresh().is_empty(), "none of that is news");
        receipt.settle(Went::Failed);
        let again = inbox.take_fresh();
        assert_eq!(again.len(), 2, "{again:?}");
        assert!(again.iter().all(|item| inbox.items.contains(item)));
        assert_eq!(again[0].occurrence, 77);
        assert!(inbox.take_fresh().is_empty(), "once");

        inbox.note(item("d"));
        send(&mut inbox).settle(Went::Written);
        assert!(inbox.take_fresh().is_empty(), "it went");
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
        // A burst with something asked in it says what's asked, and counts the rest.
        notifier.push("infra", "Codex finished");
        notifier.push_kind("api-server", "Claude Code asks to run cargo publish", true);
        notifier.push("paper", "Tests failed");
        assert_eq!(
            notifier.due(start + GAP * 5),
            Some((
                "Cellix · api-server".to_string(),
                "Claude Code asks to run cargo publish · 2 more in infra and paper".to_string()
            ))
        );
        notifier.push("infra", "Codex finished");
        notifier.clear();
        assert_eq!(notifier.due(start + GAP * 4), None, "the person came back");
    }
}
