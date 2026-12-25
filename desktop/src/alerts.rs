//! The desktop inbox receives snapshots, never commands. Reading a notification here cannot
//! approve or otherwise act on a remote agent's request. Dismiss lets go of its notification
//! in the workspace too, as the × there does, and answers nothing.
use super::{
    Bookmark, Desktop, Kind,
    chrome::{Icon, draw},
};
use egui::{Align, Button, Context, Frame, Label, Layout, RichText, Sense, Stroke, Ui, vec2};
use serde::Deserialize;
use std::time::{Duration, Instant};

const HISTORY: usize = 64;
/// The button of a row that still waits, which opens its workspace at the tab it waits in.
pub(crate) const GO_TO_TAB: &str = "Go to Tab";
/// The button of an answer to a comment, as the terminal's Notifications has it.
const OPEN_THREAD: &str = "Open Thread";

/// What the button that opens a row of `kind` says, by the key of what it opens where that still
/// waits, and whether its tab is `unknown`, which lists the agents.
fn opens(key: Option<&str>, kind: &str, unknown: bool) -> &'static str {
    let Some(key) = key else {
        return "Open workspace";
    };
    let own = if kind == "Reply" {
        OPEN_THREAD
    } else {
        GO_TO_TAB
    };
    cellix_wire::InboxItem::pressed(key, unknown).unwrap_or(own)
}
const GAP: Duration = Duration::from_secs(5);
/// How long a workspace is in front before its finished news counts as seen (#171).
const SEEN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Deserialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub needs: bool,
    pub kind: String,
    pub age: u64,
    /// Absent with a legacy peer. Mirroring a row from a new server
    /// does not grant permission to put it on the lock screen.
    #[serde(default)]
    pub announce: Option<bool>,
    /// What waits, by the key its workspace's inbox has it under: from a summary over the
    /// wire, never from a terminal's report, which leaves keys out. Go to Tab sends it back
    /// to that workspace's own server; it's never drawn or said.
    #[serde(skip)]
    pub key: Option<String>,
    /// No tab is known to be its agent's, so opening it lists the agents: from a summary.
    #[serde(skip)]
    pub unknown_tab: bool,
    /// The agent that asks, by its tab's name: from a summary, as `key` is, and only for an
    /// ask. A workspace's line in the sidebar names it (#171).
    #[serde(skip)]
    pub who: Option<String>,
    /// Which time its server noted it, as `key` comes: what a Dismiss names, so it lets go of
    /// this request alone. 0 where it isn't known.
    #[serde(skip)]
    pub occurrence: u64,
    /// What a note says under its title, where its key says it's one: a kernel's process and
    /// where to end it, which tells two of one notebook apart. From a summary.
    #[serde(skip)]
    pub detail: Option<String>,
}

impl Item {
    /// Whether it's a note, by its key, rather than something done.
    fn is_note(&self) -> bool {
        (self.key.as_deref()).is_some_and(cellix_wire::InboxItem::is_note)
    }
}

/// How long a dismissed request may still be in what its server says before it's shown again:
/// what the server sent before it heard the Dismiss can still be on its way.
const LETTING_GO: Duration = Duration::from_secs(3);

/// Whether a workspace's server took a Dismiss: only then is the request gone everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dismissed {
    /// Its server was told.
    Told,
    /// The workspace is away; what still stands shows again once it's back.
    Away,
    /// Its server is too old to take one from here.
    Unknown,
    /// It couldn't be sent.
    Failed,
}

/// What a card says where its server is too old to take the Dismiss.
const NOT_DISMISSED: &str = "Not dismissed: dismiss it in the workspace's own Notifications.";
/// What a card says where the Dismiss couldn't be sent.
const NOT_SENT: &str = "Not dismissed: the workspace couldn't be told. Try again.";
/// What the page says of news let go of where its workspace can't be told.
const HERE_ONLY: &str = "Dismissed here only";

struct Row {
    item: Item,
    received: Instant,
    current: bool,
    read: bool,
    dismissed: bool,
    pending: bool,
    /// When its server was told of the Dismiss; None where Desktop alone hides it.
    told: Option<Instant>,
    /// Dismissed while its workspace was away, or cut off since its server was told.
    away: bool,
    /// Dismissed on this Desktop alone, since its server can't be told.
    here_only: bool,
    /// Whether it was read before its Dismiss, which it is again if it comes back.
    was_read: bool,
    /// Why a Dismiss pressed on it wasn't taken.
    refused: Option<&'static str>,
}

impl Row {
    fn age(&self, now: Instant) -> u64 {
        self.item
            .age
            .saturating_add(now.saturating_duration_since(self.received).as_secs())
    }

    fn mark_read(&mut self) {
        self.read = true;
        self.pending = false;
    }

    fn dismiss(&mut self) {
        self.was_read = self.read;
        self.mark_read();
        self.dismissed = true;
        self.refused = None;
    }

    /// Dismiss was pressed, and `came` of it at `now`. What still waits is hidden only where
    /// its server lets go of it too, or can't be asked until it's back: the workspace's bar
    /// went on counting three that Desktop alone had let go of (#287). News alone may go from
    /// this Desktop where its server can't be told, and the page says so.
    fn dismiss_pressed(&mut self, came: Dismissed, now: Instant) {
        if self.current {
            self.refused = match came {
                Dismissed::Failed => Some(NOT_SENT),
                Dismissed::Unknown if self.item.needs => Some(NOT_DISMISSED),
                _ => None,
            };
            if self.refused.is_some() {
                return;
            }
        }
        self.dismiss();
        self.told = (came == Dismissed::Told).then_some(now);
        self.away = came == Dismissed::Away;
        self.here_only = self.current && came == Dismissed::Unknown;
    }

    /// The Dismiss never reached its server, or something else waits under its key: it shows
    /// again, `read` or not.
    fn come_back(&mut self, read: bool) {
        (self.read, self.dismissed, self.refused) = (read, false, None);
        (self.told, self.away, self.here_only) = (None, false, false);
    }

    /// Its server, at `at`, says `item` waits under this row's key.
    fn heard(&mut self, item: &Item, at: Instant) {
        let counted = item.occurrence != 0 && self.item.occurrence != 0;
        // Which question it is: by its occurrence where the server says it both times, else by
        // its kind and words.
        let other = if counted {
            item.occurrence != self.item.occurrence
        } else {
            (&item.kind, &item.title) != (&self.item.kind, &self.item.title)
        };
        // A server too old to say which time it was noted: younger than it would be by now,
        // it was noted again.
        let again = self.here_only && item.age + 2 < self.age(at);
        if again || other {
            // Another request under the same key, as when an agent asks again at once.
            let said = item.title != self.item.title;
            self.come_back(false);
            self.pending = said && item.age <= 30 && item.announce != Some(false);
        } else if self.dismissed
            && (self.away || self.told.is_some_and(|told| at > told + LETTING_GO))
        {
            // It still stands there, so it does here: the Dismiss never reached its server.
            self.come_back(self.was_read);
        }
        self.item = item.clone();
        self.received = at;
        self.current = true;
    }
}

struct Source {
    entry: Bookmark,
    at: Option<Instant>,
    live: bool,
    rows: Vec<Row>,
}

impl Source {
    fn sync(&mut self, items: &[Item], at: Option<Instant>, live: bool) {
        self.live = live && at.is_some();
        if !self.live {
            for row in &mut self.rows {
                row.pending = false;
                row.away |= row.told.take().is_some();
            }
            return;
        }
        let Some(at) = at.filter(|at| self.at.is_none_or(|old| *at > old)) else {
            return;
        };
        self.at = Some(at);
        // A session reuses its key on the next turn. Once the question
        // has left the live inbox, replace its history when it returns.
        self.rows
            .retain(|row| row.current || !items.iter().any(|i| i.id == row.item.id));
        for row in &mut self.rows {
            row.current = false;
        }
        for item in items {
            if item.id.is_empty() {
                continue;
            }
            if let Some(row) = self.rows.iter_mut().find(|r| r.item.id == item.id) {
                // A heartbeat or transport replacement must not reannounce a
                // request the person has already read or dismissed.
                row.heard(item, at);
            } else {
                self.rows.push(Row {
                    item: item.clone(),
                    received: at,
                    current: true,
                    read: false,
                    dismissed: false,
                    // Old requests stay visible on first attach without
                    // generating a fresh burst of operating-system alerts.
                    pending: item.age <= 30 && item.announce != Some(false),
                    told: None,
                    away: false,
                    here_only: false,
                    was_read: false,
                    refused: None,
                });
            }
        }
        let mut history = 0usize;
        self.rows.retain_mut(|row| {
            if row.current {
                return true;
            }
            row.mark_read();
            if row.dismissed {
                return false;
            }
            history += 1;
            true
        });
        // Keep all outstanding requests. History is session-local and bounded.
        let mut excess = history.saturating_sub(HISTORY);
        self.rows.retain(|row| {
            if !row.current && excess > 0 {
                excess -= 1;
                return false;
            }
            true
        });
    }
}

#[derive(Default)]
pub(super) struct Center {
    #[cfg(all(feature = "visual", unix))]
    preview: bool,
    sources: Vec<Source>,
    /// The workspace in front, and since when.
    front: Option<(Bookmark, Instant)>,
    last_sent: Option<Instant>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// The workspace whose news was last let go of here alone, which the page says until the
    /// next press on a card.
    here_only: Option<String>,
}

/// What a press on a card's Dismiss was on, as it was shown when it began.
struct Pressed {
    entry: Bookmark,
    id: String,
    occurrence: u64,
}

impl Center {
    #[cfg(all(feature = "visual", unix))]
    /// `done_seen` marks the finished turn read, as the Notifications page shows one; the
    /// sidebar's scenes leave it new, so each of the three rows says what it wants (#171).
    pub(super) fn preview(&mut self, entries: &[Bookmark], done_seen: bool) {
        self.preview = true;
        // One of each that a notification wants of the person (#127): leave to give and a
        // question to answer, in this Mac's workspace; a failed run; a finished turn.
        // The page's scenes have the news that once counted as needing the person too: an answer to
        // a comment and a port two agents want (#287).
        let news = [
            ("Finished", "Claude Code finished its turn", 720, false),
            (
                "Reply",
                "Codex answered your comment on refunds.rs:42",
                780,
                false,
            ),
            (
                "Clash",
                "Claude Code and Codex both want port 3000",
                840,
                false,
            ),
        ];
        let groups: [&[(&str, &str, u64, bool)]; 3] = [
            &[
                (
                    "Permission",
                    "Claude Code asks to run cargo publish",
                    60,
                    true,
                ),
                (
                    "Question",
                    "Codex asks: which table to migrate first?",
                    120,
                    true,
                ),
            ],
            &[(
                "TestFailed",
                "1 of 14 tests failed · refunds::rejects_twice",
                300,
                false,
            )],
            if done_seen { &news } else { &news[..1] },
        ];
        for (at, rows) in groups.into_iter().enumerate() {
            let items: Vec<Item> = (rows.iter().enumerate())
                .map(|(n, (kind, text, age, needs))| Item {
                    id: format!("{at}-{n}"),
                    announce: None,
                    title: (*text).into(),
                    kind: (*kind).into(),
                    needs: *needs,
                    age: *age,
                    key: None,
                    occurrence: 0,
                    unknown_tab: false,
                    detail: None,
                    // The agent an ask names first, as a hook's detail has it.
                    who: (text.split_once(" asks").map(|(who, _)| who.to_owned()))
                        .filter(|_| *needs),
                })
                .collect();
            self.sync(&entries[at], &items, Some(Instant::now()), true);
        }
        if done_seen {
            for row in &mut self.sources[2].rows {
                if row.item.kind == "Finished" {
                    row.mark_read();
                }
            }
        }
    }

    /// Rows with no tab to go to, as a workspace sends them: an agent's wish to start another,
    /// which its card asks, and a finished turn whose tab has closed since (#365). With
    /// `kernel`, that turn and a notebook's kernel nobody saw end, a note that opens it (#322).
    #[cfg(all(feature = "visual", unix))]
    pub(super) fn preview_no_tab(&mut self, entry: &Bookmark, kernel: bool) {
        self.preview = true;
        let row = |key: &str, kind: &str, title: &str, age| Item {
            id: key.into(),
            announce: None,
            title: title.into(),
            kind: kind.into(),
            needs: kind == "Permission",
            age,
            key: Some(key.into()),
            occurrence: 0,
            unknown_tab: true,
            detail: None,
            who: None,
        };
        let first = match kernel {
            true => row(
                "kernel:7",
                "Finished",
                "The kernel of analysis.ipynb may still run",
                60,
            ),
            false => row(
                "start:reviewer#1",
                "Permission",
                "Claude Code wants to start Codex as reviewer",
                60,
            ),
        };
        let done = row("done:1", "Finished", "Codex finished its turn", 240);
        let mut items = [first, done];
        items[0].detail = kernel.then(|| {
            "Process 48213 wasn't seen to end. If it still runs, end it in Activity Monitor".into()
        });
        self.sync(entry, &items, Some(Instant::now()), true);
    }

    fn sync(&mut self, entry: &Bookmark, items: &[Item], at: Option<Instant>, live: bool) {
        if let Some(source) = self.sources.iter_mut().find(|s| s.entry.same_target(entry)) {
            if source.entry != *entry {
                source.entry.clone_from(entry);
            }
            source.sync(items, at, live);
        } else if live && at.is_some() {
            let mut source = Source {
                entry: entry.clone(),
                live: true,
                at: None,
                rows: Vec::new(),
            };
            source.sync(items, at, live);
            self.sources.push(source);
        }
    }

    /// The line under a workspace's name in the sidebar (#171), from the rows its
    /// Notifications show and in the words `want::line` gives them: one list, so the row, the
    /// bell and the page say the same. None while it isn't live, where the row says why.
    pub(super) fn line(&self, entry: &Bookmark) -> Option<cellix_components::want::Line> {
        use cellix_components::want::{Waiting, line};
        let source = (self.sources.iter()).find(|s| s.live && s.entry.same_target(entry))?;
        let now = Instant::now();
        let rows: Vec<(&Row, String)> = (source.rows.iter())
            .filter(|r| !r.dismissed)
            .map(|r| (r, title(&r.item.title)))
            .collect();
        let waiting: Vec<Waiting> = (rows.iter())
            .map(|(r, title)| Waiting {
                kind: &r.item.kind,
                key: r.item.key.as_deref(),
                title,
                who: r.item.who.as_deref(),
                age: r.age(now),
                current: r.current,
                seen: r.read,
            })
            .collect();
        line(&waiting)
    }

    /// Notes the workspace in front: once it has been for `SEEN`, its finished news is seen,
    /// and goes from its line and the bell's count together (#171). What still needs the
    /// person stays unread until it's read or answered.
    fn in_front(&mut self, front: Option<&Bookmark>, now: Instant) {
        let Some(front) = front else {
            self.front = None;
            return;
        };
        let since = match &self.front {
            Some((entry, since)) if entry.same_target(front) => *since,
            _ => {
                self.front = Some((front.clone(), now));
                now
            }
        };
        if now.saturating_duration_since(since) < SEEN {
            return;
        }
        use cellix_components::want::Want;
        // An answer to a comment is read when its comment is, which its server says: being
        // in front of its workspace doesn't show it (claude-1, #287).
        let done = |row: &Row| {
            matches!(Want::of_kind(&row.item.kind), Want::Done | Want::Notice)
                && !matches!(row.item.kind.as_str(), "Reply" | "reply")
        };
        for source in (self.sources.iter_mut()).filter(|s| s.live && s.entry.same_target(front)) {
            for row in (source.rows.iter_mut()).filter(|r| !r.read && done(r)) {
                row.mark_read();
            }
        }
    }

    fn unread(&self) -> usize {
        self.sources
            .iter()
            .filter(|s| s.live)
            .flat_map(|s| &s.rows)
            .filter(|r| !r.read)
            .count()
    }

    fn mark_all_read(&mut self) {
        for row in self.sources.iter_mut().flat_map(|s| &mut s.rows) {
            row.mark_read();
        }
    }

    /// Whether a row is finished news rather than something still waiting on
    /// the person: everything but a request that's current, and a note that only Dismiss
    /// takes away while it stands (`InboxItem::is_note`).
    fn finished(row: &Row) -> bool {
        !row.dismissed && !((row.item.needs || row.item.is_note()) && row.current)
    }

    /// How many rows Clear finished would take away.
    fn finished_count(&self) -> usize {
        self.sources
            .iter()
            .flat_map(|s| &s.rows)
            .filter(|r| Self::finished(r))
            .count()
    }

    /// Clear finished, as the terminal's Notifications has it: finished turns,
    /// updates and earlier history go, and what still needs the person stays
    /// until it's answered.
    fn clear_finished(&mut self) {
        for row in self.sources.iter_mut().flat_map(|s| &mut s.rows) {
            if Self::finished(row) {
                row.dismiss();
            }
        }
    }

    // One notification for a burst across all Spaces. No workspace names,
    // remote titles, hostnames or terminal text reach the lock screen. What a
    // workspace on this Mac asks is said, as the terminal's notification says
    // it: "An agent needs your attention" said not what for (to-do 63). A
    // remote peer's words stay off it, as before.
    fn due(&mut self, now: Instant, enabled: bool) -> Option<String> {
        if enabled
            && (self
                .last_sent
                .is_some_and(|t| now.saturating_duration_since(t) < GAP)
                || self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| !worker.is_finished()))
        {
            return None;
        }
        let mut count = 0usize;
        let mut needs = false;
        // The newest local ask, said in full.
        let mut said: Option<(u64, String)> = None;
        for source in &mut self.sources {
            let local = source.entry.kind == Kind::Local;
            for row in &mut source.rows {
                if std::mem::take(&mut row.pending) && row.age(now) <= 60 {
                    count += 1;
                    needs |= row.item.needs;
                    let age = row.age(now);
                    if local && row.item.needs && said.as_ref().is_none_or(|(a, _)| age < *a) {
                        // A system notification can't be coloured: what it wants leads its
                        // words instead, "Needs approval: …" (#127).
                        let want = cellix_components::want::Want::of_kind(&row.item.kind);
                        said = Some((age, format!("{}: {}", want.word(), title(&row.item.title))));
                    }
                }
            }
        }
        if !enabled || count == 0 {
            return None;
        }
        self.last_sent = Some(now);
        Some(match (said, count) {
            (Some((_, what)), 1) => what,
            (Some((_, what)), 2) => format!("{what} · 1 more"),
            (Some((_, what)), n) => format!("{what} · {} more", n - 1),
            (None, _) if needs => "An agent needs your attention.".to_string(),
            (None, _) => "New agent activity.".to_string(),
        })
    }
}

fn age(seconds: u64) -> String {
    match seconds {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86400),
    }
}

// Display untrusted peer text on a separate line from desktop-owned metadata.
fn title(raw: &str) -> String {
    let text: String = raw
        .chars()
        .filter(|ch| !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(240)
        .collect();
    if text.trim().is_empty() {
        "Agent update".into()
    } else {
        text
    }
}

fn category(kind: &str) -> &'static str {
    match kind {
        "Permission" | "permission" => "Permission request",
        "Plan" | "plan" => "Plan review",
        "Reply" | "reply" => "Reply",
        "Finished" | "finished" => "Finished",
        "TestFailed" | "test_failed" => "Test failed",
        "Context" | "context" => "Context nearly full",
        "Question" | "question" => "Question",
        "Compass" | "compass" => "Compass",
        "Clash" | "clash" => "Two agents meet",
        _ => "Activity",
    }
}

/// The height of a notification card's buttons: pills, as Open and Stop are.
const CARD_BUTTON_H: f32 = 26.;

/// The amber of what needs the person, in the theme the window is in.
pub(crate) fn approval_colour(ui: &Ui) -> egui::Color32 {
    let theme = cellix_components::theme::Theme::named(Some(if ui.visuals().dark_mode {
        "dark"
    } else {
        "light"
    }));
    let cellix_render::Rgb(r, g, b) = theme.approval;
    egui::Color32::from_rgb(r, g, b)
}

/// What a notification wants of the person as a pill of its colour, its shape and its verb in
/// it, every pill as wide as the widest verb's so the titles line up, with more than 8 px of
/// air before the shape and after the verb (#127, the person's pick C).
fn want_pill(ui: &mut Ui, want: cellix_components::want::Want) -> egui::Response {
    use cellix_components::want::Want;
    let theme = cellix_components::theme::Theme::named(Some(if ui.visuals().dark_mode {
        "dark"
    } else {
        "light"
    }));
    let rgb = |cellix_render::Rgb(r, g, b): cellix_render::Rgb| egui::Color32::from_rgb(r, g, b);
    let font = egui::FontId::new(11., egui::FontFamily::Proportional);
    let galley = |ui: &Ui, verb: &str, ink| {
        ui.painter()
            .layout_no_wrap(verb.to_string(), font.clone(), ink)
    };
    let widest = (Want::ALL.iter())
        .map(|w| galley(ui, w.verb(), egui::Color32::WHITE).size().x)
        .fold(0., f32::max);
    const AIR: f32 = 9.;
    const SHAPE: f32 = 11.;
    const GAP: f32 = 5.;
    // Tall enough that the ring keeps 8 px of air over and under it.
    let size = vec2(AIR + SHAPE + GAP + widest + AIR, 22.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let fill = rgb(want.colour(&theme));
    let ink = rgb(want.ink(&theme));
    let p = ui.painter();
    p.rect_filled(rect, rect.height() / 2., fill);
    let at = egui::pos2(rect.left() + AIR + SHAPE / 2., rect.center().y);
    shape(p, at, SHAPE / 2., want, ink, fill);
    let words = galley(ui, want.verb(), ink);
    let top = rect.center().y - words.size().y / 2.;
    p.galley(egui::pos2(rect.left() + AIR + SHAPE + GAP, top), words, ink);
    response
}

/// A kind's shape, so they differ without colour: a ring round a dot, a question mark, a
/// cross, a tick, an exclamation mark.
pub(crate) fn shape(
    p: &egui::Painter,
    at: egui::Pos2,
    r: f32,
    want: cellix_components::want::Want,
    ink: egui::Color32,
    ground: egui::Color32,
) {
    use cellix_components::want::Want;
    let pen = Stroke::new((r / 3.5).max(1.3), ground);
    match want {
        Want::Approval => {
            p.circle_stroke(at, r - 0.8, Stroke::new((r / 3.2).max(1.4), ink));
            p.circle_filled(at, r * 0.34, ink);
        }
        Want::Question | Want::Notice => {
            p.circle_filled(at, r, ink);
            p.text(
                at,
                egui::Align2::CENTER_CENTER,
                if want == Want::Notice { "!" } else { "?" },
                egui::FontId::proportional(r * 1.5),
                ground,
            );
        }
        Want::Failed => {
            p.circle_filled(at, r, ink);
            let d = r * 0.42;
            p.line_segment([at + vec2(-d, -d), at + vec2(d, d)], pen);
            p.line_segment([at + vec2(-d, d), at + vec2(d, -d)], pen);
        }
        Want::Done => {
            p.circle_filled(at, r, ink);
            p.line(
                vec![
                    at + vec2(-r * 0.45, 0.),
                    at + vec2(-r * 0.1, r * 0.35),
                    at + vec2(r * 0.45, -r * 0.35),
                ],
                pen,
            );
        }
    }
}

/// The bundle Cellix.app is packaged as (`.github/package-desktop.py`). macOS
/// shows a notification as coming from an app, and Desktop names its own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const BUNDLE: &str = "com.quill27f.cellix";

/// Names the app notifications come from, once, before the first. Left to
/// itself, notify-rust looks for an app called "use_default" with AppleScript,
/// and macOS answers that with a "Where is use_default?" dialog asking the
/// person to choose an application.
#[cfg(target_os = "macos")]
fn name_the_sender() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = notify_rust::set_application(BUNDLE);
    });
}

impl Desktop {
    pub(super) fn notify(&mut self, ctx: &Context) {
        #[cfg(all(feature = "visual", unix))]
        if self.alerts.preview {
            return;
        }
        self.alerts
            .sources
            .retain(|s| self.tabs.iter().any(|t| t.entry.same_target(&s.entry)));
        for tab in &self.tabs {
            if matches!(
                tab.entry.kind,
                Kind::Local | Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand
            ) {
                self.alerts.sync(
                    &tab.entry,
                    tab.client.alerts(),
                    tab.client.alerts_at(),
                    tab.client.live() && !tab.disconnected,
                );
            }
        }
        let focused = ctx.input(|i| i.focused);
        let front = (focused && self.page == crate::Page::Session)
            .then(|| self.tabs.get(self.current).map(|t| &t.entry))
            .flatten();
        self.alerts.in_front(front, Instant::now());
        let enabled = self.library.notify && !focused;
        if let Some(body) = self.alerts.due(Instant::now(), enabled) {
            // Notification services can block or be unavailable. Never block
            // the terminal pump, and keep at most one outstanding OS call.
            self.alerts.worker = std::thread::Builder::new()
                .name("cellix-notify".into())
                .spawn(move || {
                    #[cfg(target_os = "macos")]
                    name_the_sender();
                    let _ = notify_rust::Notification::new()
                        .summary("Cellix")
                        .body(&body)
                        .show();
                })
                .ok();
        }
    }

    /// Dismiss on a card: its workspace's server lets go of the request as it does for the ×
    /// in its own Notifications, so its bar, the bell, the row and the card go together (#287).
    /// The agent isn't answered, and its tab keeps its mark while it asks.
    /// Only what was `pressed` goes: another request come in its place stays, unread.
    fn dismiss_row(&mut self, pressed: &Pressed) {
        let Some(row) = (self.alerts.sources.iter_mut())
            .find(|s| s.entry.same_target(&pressed.entry))
            .and_then(|s| {
                (s.rows.iter_mut())
                    .find(|r| r.item.id == pressed.id && r.item.occurrence == pressed.occurrence)
            })
        else {
            return;
        };
        let tab = (self.tabs.iter_mut()).find(|t| t.entry.same_target(&pressed.entry));
        let came = match (tab, &row.item.key) {
            _ if !row.current => Dismissed::Unknown,
            (Some(tab), _) if tab.disconnected || !tab.client.live() => Dismissed::Away,
            (Some(tab), Some(key)) => tab.client.dismiss(key, pressed.occurrence),
            _ => Dismissed::Unknown,
        };
        row.dismiss_pressed(came, Instant::now());
        self.alerts.here_only = row.here_only.then(|| pressed.entry.name.clone());
    }

    pub(super) fn alert_count(&self) -> usize {
        self.alerts.unread()
    }

    pub(super) fn notifications(&mut self, ui: &mut Ui) {
        let accent = ui.visuals().hyperlink_color;
        let muted = ui.visuals().weak_text_color();
        let card = ui.visuals().window_fill();
        let line = ui.visuals().widgets.noninteractive.bg_stroke;
        let count = self.alert_count();
        let finished = self.alerts.finished_count();
        // What needs the person is amber, whatever the accent is (the person's rule, 2026-12-19).
        let amber = approval_colour(ui);
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            ui.heading("Notifications");
            if count > 0 {
                Frame::NONE
                    .fill(accent.gamma_multiply(0.14))
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{count} unread"))
                                .size(12.)
                                .color(accent),
                        );
                    });
            }
            if count > 0 || finished > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // Right to left: the first added stands at the right end.
                    if finished > 0
                        && ui
                            .add(Button::new("Clear finished").corner_radius(CARD_BUTTON_H / 2.))
                            .on_hover_text(
                                "Remove finished turns and updates; what needs you stays",
                            )
                            .clicked()
                    {
                        self.alerts.clear_finished();
                    }
                    if count > 0
                        && ui
                            .add(Button::new("Mark all as read").corner_radius(CARD_BUTTON_H / 2.))
                            .clicked()
                    {
                        self.alerts.mark_all_read();
                    }
                });
            }
        });
        let live = self.alerts.sources.iter().filter(|s| s.live).count();
        let sub = match live {
            0 => "All machines".into(),
            1 => "All machines  ·  1 connected workspace".into(),
            _ => format!("All machines  ·  {live} connected workspaces"),
        };
        ui.weak(sub);
        if let Some(name) = &self.alerts.here_only {
            ui.weak(format!(
                "{HERE_ONLY}: {name}'s own Notifications still have it."
            ));
        }
        ui.add_space(10.);
        ui.separator();
        let now = Instant::now();
        let mut rows = Vec::new();
        for source in &mut self.alerts.sources {
            for row in source.rows.iter_mut().filter(|r| !r.dismissed) {
                let group = match (source.live, row.current, row.item.needs) {
                    (_, false, _) => 3,
                    (false, _, _) => 2,
                    (true, _, true) => 0,
                    _ => 1,
                };
                rows.push((group, row.age(now), &source.entry, row));
            }
        }
        if rows.is_empty() {
            // The scroll area has unbounded height. Position the illustration
            // against the visible viewport so short windows still fit the text.
            let space = ui.clip_rect().bottom() - ui.cursor().top();
            ui.add_space(((space - 160.) * 0.38).clamp(16., 240.));
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(96., 76.), Sense::hover());
                let center = r.center();
                let p = ui.painter();
                p.circle_stroke(center, 36., Stroke::new(1., accent.gamma_multiply(0.18)));
                p.circle_filled(center, 26., accent.gamma_multiply(0.13));
                draw(ui, center, Icon::Bell, accent);
                let check = center + vec2(17., 17.);
                p.circle_filled(check, 11., ui.visuals().panel_fill);
                p.circle_filled(check, 9., accent);
                p.line(
                    vec![
                        check + vec2(-4., 0.),
                        check + vec2(-1., 3.),
                        check + vec2(4., -3.),
                    ],
                    Stroke::new(1.7, ui.visuals().panel_fill),
                );
                ui.add_space(6.);
                ui.label(RichText::new("You're all caught up").size(18.).strong());
                ui.weak("Agent requests, replies and completed tasks appear here.");
                if live == 0 {
                    ui.weak("Open a workspace to receive updates.");
                }
            });
            return;
        }
        rows.sort_by_key(|(group, elapsed, _, _)| (*group, *elapsed));
        let mut section = None;
        let mut jump = None;
        let mut dismissed = None;
        for (group, elapsed, entry, row) in rows {
            if section != Some(group) {
                section = Some(group);
                ui.add_space(12.);
                let heading = ["Needs you", "Updates", "Offline · last known", "Earlier"][group];
                ui.label(RichText::new(heading).size(14.).strong());
                ui.add_space(2.);
            }
            ui.push_id(
                (
                    entry.machine_key(),
                    &entry.directory,
                    &entry.name,
                    row.item.id.clone(),
                    // A press is on what the card showed as it began: another request in its
                    // place has buttons of its own, so letting go there presses nothing.
                    row.item.occurrence,
                    (row.item.occurrence == 0)
                        .then(|| (row.item.kind.clone(), row.item.title.clone())),
                ),
                |ui| {
                    let unread = !row.read && group < 2;
                    // A card that needs the person wears amber; news keeps the accent.
                    let mark = if row.item.needs { amber } else { accent };
                    let border = if unread {
                        Stroke::new(1., mark.gamma_multiply(0.5))
                    } else {
                        line
                    };
                    Frame::NONE
                        .fill(card)
                        .stroke(border)
                        .corner_radius(12)
                        .inner_margin(16)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
                                let local = entry.kind == Kind::Local;
                                draw(
                                    ui,
                                    r.center(),
                                    if local { Icon::Laptop } else { Icon::Server },
                                    muted,
                                );
                                let when = age(elapsed);
                                let room = (ui.available_width() - 100.).max(60.);
                                ui.allocate_ui_with_layout(
                                    vec2(room, 18.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.add(
                                            Label::new(RichText::new(&entry.name).strong())
                                                .truncate(),
                                        )
                                        .on_hover_text(&entry.name);
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(when).color(muted).size(12.));
                                    if unread {
                                        let (r, _) =
                                            ui.allocate_exact_size(vec2(8., 8.), Sense::hover());
                                        ui.painter().circle_filled(r.center(), 3.5, mark);
                                    }
                                });
                            });
                            let path = format!("{}  /  {}", entry.destination(), entry.directory);
                            ui.add(
                                Label::new(RichText::new(&path).size(12.).color(muted)).truncate(),
                            )
                            .on_hover_text(path);
                            ui.add_space(3.);
                            ui.horizontal(|ui| {
                                // What it wants of the person, the same pill as in the
                                // terminal and the App's list (#127).
                                let (kind, key) = (&row.item.kind, row.item.key.as_deref());
                                let about = match row.item.is_note() {
                                    true => "Notebook kernel",
                                    false => category(kind),
                                };
                                let want = cellix_components::want::Want::of_row(kind, key);
                                want_pill(ui, want).on_hover_text(about);
                                ui.add(
                                    Label::new(RichText::new(title(&row.item.title)).size(15.))
                                        .truncate(),
                                );
                            });
                            if let Some(detail) = &row.item.detail {
                                ui.add_space(3.);
                                let words = RichText::new(detail).size(12.).color(muted);
                                ui.add(Label::new(words).wrap());
                            }
                            ui.add_space(3.);
                            ui.horizontal_wrapped(|ui| {
                                // The pills Open and Stop are on the Ports tab: one button
                                // shape in Desktop, the first the accent's, the others quiet.
                                ui.spacing_mut().interact_size.y = CARD_BUTTON_H;
                                ui.spacing_mut().button_padding = vec2(12., 3.);
                                let pill = CARD_BUTTON_H / 2.;
                                // What still waits, by its key, opens where it waits, as Go to
                                // Tab does in the terminal; the rest opens its workspace.
                                let key = row.item.key.clone().filter(|_| row.current);
                                let word =
                                    opens(key.as_deref(), &row.item.kind, row.item.unknown_tab);
                                let open = Button::new(RichText::new(word).color(accent))
                                    .fill(accent.gamma_multiply(0.12))
                                    .corner_radius(pill);
                                if ui.add(open).clicked() {
                                    // Opening an answer's thread doesn't read it: its words
                                    // showing there do, which its server says. It may be
                                    // away, or the comment's file gone.
                                    if row.item.kind != "Reply" {
                                        row.mark_read();
                                    }
                                    jump = Some((entry.clone(), key));
                                }
                                if !row.read
                                    && ui
                                        .add(Button::new("Mark read").corner_radius(pill))
                                        .clicked()
                                {
                                    row.mark_read();
                                }
                                if ui.add(Button::new("Dismiss").corner_radius(pill)).clicked() {
                                    dismissed = Some(Pressed {
                                        entry: entry.clone(),
                                        id: row.item.id.clone(),
                                        occurrence: row.item.occurrence,
                                    });
                                }
                            });
                            if let Some(why) = row.refused {
                                ui.add_space(3.);
                                ui.label(RichText::new(why).size(12.).color(amber));
                            }
                        });
                },
            );
        }
        if let Some(pressed) = dismissed {
            self.dismiss_row(&pressed);
        }
        if let Some((entry, key)) = jump
            && let Some(index) = self.tabs.iter().position(|t| t.entry.same_target(&entry))
        {
            self.tabs[index].in_shell = false;
            self.select(index);
            match key {
                Some(key) => self.tabs[index].client.go_to_tab(key),
                None => self.tabs[index].client.drop_going(),
            }
        }
    }
}

#[cfg(test)]
mod tests {

    /// Notifications name the bundle Cellix.app is packaged with, so macOS
    /// never asks the person to choose an application for them.
    #[test]
    fn notifications_name_the_bundle_cellix_app_is_packaged_as() {
        let packaging = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/package-desktop.py"),
        )
        .expect("the packaging script");
        let line = format!("\"CFBundleIdentifier\": \"{}\"", super::BUNDLE);
        assert!(
            packaging.contains(&line),
            "Info.plist's bundle is not {}",
            super::BUNDLE
        );
    }
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    fn bookmark(host: &str) -> Bookmark {
        Bookmark {
            space: if host.is_empty() {
                "Personal"
            } else {
                "Research"
            }
            .into(),
            name: "Cellix".into(),
            host: host.into(),
            keepalive: None,
            directory: "/work".into(),
            kind: if host.is_empty() {
                Kind::Local
            } else {
                Kind::Ssh
            },
        }
    }

    fn item(id: &str, needs: bool) -> Item {
        Item {
            id: id.into(),
            announce: None,
            needs,
            title: "Confidential project".into(),
            kind: if needs { "Plan" } else { "TestFailed" }.into(),
            age: 0,
            key: None,
            unknown_tab: false,
            detail: None,
            who: None,
            occurrence: 0,
        }
    }

    #[test]
    fn only_a_routed_inbox_item_can_create_a_desktop_banner() {
        let start = Instant::now();
        let entry = bookmark("remote");
        let mut center = Center::default();
        let mut row = item("same", true);
        row.announce = Some(false);
        center.sync(&entry, &[row.clone()], Some(start), true);
        assert_eq!(center.unread(), 1);
        assert_eq!(center.due(start, true), None);
        let mut next = item("next", true);
        next.announce = Some(true);
        center.sync(&entry, &[row, next.clone()], Some(start + GAP), true);
        assert_eq!(center.unread(), 2);
        assert_eq!(
            center.due(start + GAP, true).as_deref(),
            Some("An agent needs your attention.")
        );
        center.sync(
            &entry,
            std::slice::from_ref(&next),
            Some(start + GAP * 2),
            true,
        );
        assert_eq!(center.due(start + GAP * 2, true), None);
        // A later turn from the same agent uses the same session key.
        center.sync(&entry, &[], Some(start + GAP * 3), true);
        center.sync(&entry, &[next], Some(start + GAP * 4), true);
        assert_eq!(center.unread(), 1);
        assert_eq!(
            center.due(start + GAP * 4, true).as_deref(),
            Some("An agent needs your attention.")
        );
    }

    #[test]
    fn read_and_dismiss_are_per_workspace_even_for_identical_ids() {
        let start = Instant::now();
        let mut center = Center::default();
        let local = bookmark("");
        let remote = bookmark("lab");
        let items = [item("same", true), item("same", true)];
        center.sync(&local, &items, Some(start), true);
        center.sync(&remote, &items, Some(start), true);
        assert_eq!(center.unread(), 2);
        center.sources[0].rows[0].dismiss();
        assert_eq!(center.unread(), 1);
        let later = start + GAP;
        center.sync(&local, &items, Some(later), true);
        assert!(center.sources[0].rows[0].dismissed);
        center.sync(&remote, &items, Some(start), false);
        assert_eq!(center.unread(), 0);
        assert_eq!(center.due(later, true), None);
        center.sync(&remote, &items, Some(later), true);
        assert_eq!(center.unread(), 1);
        assert_eq!(center.due(later, true), None);
        center.mark_all_read();
        assert_eq!(center.unread(), 0);
        center.sync(&remote, &[item("new", false)], Some(later + GAP), true);
        assert_eq!(center.unread(), 1);
        assert!(!center.sources[1].rows[0].current);
    }

    /// Clear finished takes away finished news and history, as the terminal's
    /// does, and keeps a request that still needs the person; what it took
    /// doesn't come back with the next snapshot.
    #[test]
    fn clear_finished_keeps_what_needs_you_and_takes_the_rest_for_good() {
        let start = Instant::now();
        let mut center = Center::default();
        let local = bookmark("");
        center.sync(&local, &[item("old", false)], Some(start), true);
        let later = start + GAP;
        let now = [item("ask", true), item("done", false)];
        center.sync(&local, &now, Some(later), true);
        assert_eq!(center.finished_count(), 2, "the earlier row and the update");
        center.clear_finished();
        assert_eq!(center.finished_count(), 0);
        let left: Vec<_> = center.sources[0]
            .rows
            .iter()
            .filter(|r| !r.dismissed)
            .map(|r| r.item.id.as_str())
            .collect();
        assert_eq!(left, ["ask"]);
        center.sync(&local, &now, Some(later + GAP), true);
        let left = center.sources[0]
            .rows
            .iter()
            .filter(|r| !r.dismissed)
            .count();
        assert_eq!(left, 1, "a cleared update stays cleared");
    }

    /// A kernel that may still run is a note, not something done: Clear finished leaves it, its
    /// workspace's line says so, and Dismiss alone takes it away (#322).
    #[test]
    fn a_kernels_note_is_no_finished_turn() {
        let start = Instant::now();
        let mut center = Center::default();
        let local = bookmark("");
        let mut kernel = item("kernel", false);
        kernel.kind = "Finished".into();
        kernel.key = Some("kernel:7".into());
        center.sync(&local, &[kernel], Some(start), true);
        assert_eq!(
            center.line(&local).map(|line| line.want),
            Some(cellix_components::want::Want::Notice)
        );
        assert_eq!(center.finished_count(), 0);
        center.clear_finished();
        assert!(!center.sources[0].rows[0].dismissed);
        center.sources[0].rows[0].dismiss();
        assert!(center.line(&local).is_none());
    }

    #[test]
    fn private_system_alerts_coalesce_and_ignored_events_never_replay() {
        let mut center = Center::default();
        let now = Instant::now();
        let remote = bookmark("private-host");
        center.sync(&remote, &[item("1", false)], Some(now), true);
        assert_eq!(
            center.due(now, true).as_deref(),
            Some("New agent activity.")
        );
        let next = now + Duration::from_secs(1);
        center.sync(
            &remote,
            &[item("2", false), item("3", true)],
            Some(next),
            true,
        );
        assert_eq!(center.due(next, true), None);
        assert_eq!(
            center.due(now + GAP, true).as_deref(),
            Some("An agent needs your attention.")
        );
        assert_eq!(center.due(now + GAP * 2, true), None);
        center.sync(&remote, &[item("4", true)], Some(now + GAP * 3), true);
        assert_eq!(center.due(now + GAP * 3, false), None);
        assert_eq!(center.due(now + GAP * 4, true), None);
        assert_eq!(center.unread(), 1);
        let old = Item {
            age: 120,
            ..item("5", true)
        };
        center.sync(&remote, &[old], Some(now + GAP * 5), true);
        assert_eq!(center.due(now + GAP * 5, true), None);
        assert_eq!(center.unread(), 1);
    }

    /// A workspace on this Mac has its notification say what's asked, newest first with the
    /// rest counted; a remote one's words never reach it (to-do 63).
    #[test]
    fn a_local_ask_is_said_and_a_remote_one_is_not() {
        let mut center = Center::default();
        let now = Instant::now();
        let mut local = bookmark("this-mac");
        local.kind = Kind::Local;
        let asks = Item {
            title: "Claude Code asks to run cargo publish".into(),
            ..item("1", true)
        };
        center.sync(&local, std::slice::from_ref(&asks), Some(now), true);
        // What it wants leads the words, as colour can't on the lock screen (#127).
        assert_eq!(
            center.due(now, true).as_deref(),
            Some("Needs approval: Claude Code asks to run cargo publish")
        );
        let later = now + GAP;
        let news = item("2", false);
        center.sync(&local, &[asks, news.clone()], Some(later), true);
        center.sync(&bookmark("remote"), &[item("3", true)], Some(later), true);
        // Only what's new since: the finished turn, and the remote ask, said generically.
        assert_eq!(
            center.due(later, true).as_deref(),
            Some("An agent needs your attention.")
        );
        let ask = Item {
            title: "Codex asks to run cargo clean".into(),
            ..item("4", true)
        };
        let then = now + GAP * 2;
        center.sync(&local, &[news, ask], Some(then), true);
        let remote = [item("3", true), item("5", false)];
        center.sync(&bookmark("remote"), &remote, Some(then), true);
        assert_eq!(
            center.due(then, true).as_deref(),
            Some("Needs approval: Codex asks to run cargo clean · 1 more")
        );
        let question = Item {
            title: "Claude Code asks: which table first?".into(),
            kind: "Question".into(),
            ..item("6", true)
        };
        let after = now + GAP * 3;
        center.sync(&local, &[question], Some(after), true);
        assert_eq!(
            center.due(after, true).as_deref(),
            Some("Question: Claude Code asks: which table first?")
        );
    }

    #[test]
    fn a_long_running_workspace_bounds_history_and_keeps_current_alerts() {
        let now = Instant::now();
        let mut center = Center::default();
        for n in 0..100 {
            center.sync(
                &bookmark("lab"),
                &[item(&n.to_string(), true)],
                Some(now + Duration::from_secs(n)),
                true,
            );
        }
        let source = &center.sources[0];
        assert_eq!(source.rows.len(), HISTORY + 1);
        assert_eq!(center.unread(), 1);
        assert_eq!(source.rows.last().unwrap().item.id, "99");
    }

    fn paint(app: &mut Desktop, ctx: &Context, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(580., 850.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.notifications(ui));
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5)),
                _ => None,
            })
            .collect()
    }

    /// Every shape painted, with the ones a `Vec` holds flattened.
    fn shapes_of(ctx: &Context, app: &mut Desktop) -> Vec<Shape> {
        fn flat(shape: Shape, into: &mut Vec<Shape>) {
            match shape {
                Shape::Vec(inner) => inner.into_iter().for_each(|s| flat(s, into)),
                other => into.push(other),
            }
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(580., 850.))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.notifications(ui));
        output.textures_delta.clear();
        let mut all = Vec::new();
        for clipped in output.shapes {
            flat(clipped.shape, &mut all);
        }
        all
    }

    /// A card that needs the person wears amber (its unread dot), not the accent, and its
    /// three buttons are pills as Open and Stop are on the Ports tab (the tour's findings N4,
    /// N5).
    #[test]
    fn a_needs_you_card_is_amber_and_its_buttons_are_pills() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = Desktop::load(dir.path().join("settings.json"), &ctx).unwrap();
        app.page = crate::Page::Notifications;
        let lab = bookmark("lab");
        app.alerts
            .sync(&lab, &[item("a", true)], Some(Instant::now()), true);
        let amber = {
            let cellix_render::Rgb(r, g, b) =
                cellix_components::theme::Theme::named(Some("dark")).approval;
            egui::Color32::from_rgb(r, g, b)
        };
        // Two frames: the first lays out, the second paints at rest.
        shapes_of(&ctx, &mut app);
        let shapes = shapes_of(&ctx, &mut app);
        let dots: Vec<_> = shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Circle(c) if (c.radius - 3.5).abs() < 0.01 => Some(c.fill),
                _ => None,
            })
            .collect();
        assert!(dots.contains(&amber), "the unread dot is amber: {dots:?}");
        for label in ["Open workspace", "Mark read", "Dismiss"] {
            let text = shapes
                .iter()
                .find_map(|s| match s {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {label}"));
            let button = shapes
                .iter()
                .filter_map(|s| match s {
                    Shape::Rect(r) if r.rect.contains(text) && r.rect.width() < 220. => Some(r),
                    _ => None,
                })
                .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
                .unwrap_or_else(|| panic!("no button round {label}"));
            let radius = button.corner_radius.nw as f32;
            assert!(
                (radius - button.rect.height() / 2.).abs() <= 1.,
                "{label} is a pill: radius {radius} on {:?}",
                button.rect.size()
            );
        }
    }

    #[test]
    fn inbox_rows_show_host_age_and_stale_status_and_jump_across_spaces() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = Desktop::load(dir.path().join("settings.json"), &ctx).unwrap();
        let now = Instant::now();
        let lab = bookmark("lab");
        let other = bookmark("offline");
        // Invalid identities block the PTY launch before any connection attempt.
        for b in [&other, &lab] {
            app.open(b.clone(), Some("invalid".into()));
        }
        app.select(0);
        app.tabs[1].in_shell = true;
        app.space = "Personal".into();
        app.page = crate::Page::Notifications;
        app.alerts.sync(&other, &[item("a", true)], Some(now), true);
        app.alerts.sync(&other, &[], None, false);
        let review = Item {
            age: 120,
            ..item("b", true)
        };
        app.alerts.sync(&lab, &[review], Some(now), true);
        let rows = paint(&mut app, &ctx, vec![]);
        for label in [
            "Needs you",
            "lab  /  /work",
            "2 min ago",
            "Offline · last known",
            "Mark all as read",
        ] {
            assert!(
                rows.iter().any(|(s, _)| s == label),
                "Missing {label} in {rows:?}"
            );
        }
        let pos = rows.iter().find(|(s, _)| s == "Open workspace").unwrap().1;
        for pressed in [true, false] {
            paint(
                &mut app,
                &ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(app.page == crate::Page::Session);
        assert_eq!(app.current, 1);
        assert_eq!(app.space, "Research");
        assert!(!app.tabs[1].in_shell);
        assert_eq!(app.alert_count(), 0);
    }

    /// A workspace's window with its server played by the test: linked again, it says who
    /// it is, draws, and sends what waits under `keys`; it returns once the window has it.
    #[cfg(unix)]
    fn serve(
        term: &mut crate::terminal::Terminal,
        ctx: &Context,
        keys: &[&str],
    ) -> std::os::unix::net::UnixStream {
        use cellix_wire::InboxKind;
        let inbox = (keys.iter())
            .map(|key| {
                waits(
                    InboxKind::Permission,
                    key,
                    "Claude asks to run a command",
                    "",
                    2,
                )
            })
            .collect();
        serve_items(term, ctx, inbox)
    }

    /// What waits in a workspace, as its server's summary says it.
    #[cfg(unix)]
    fn waits(
        kind: cellix_wire::InboxKind,
        key: &str,
        title: &str,
        detail: &str,
        ago: u64,
    ) -> cellix_wire::InboxItem {
        cellix_wire::InboxItem {
            kind,
            key: key.into(),
            title: title.into(),
            detail: detail.into(),
            ago_ms: ago * 1000,
            target: cellix_wire::InboxTarget::Unknown,
            answerable: false,
            folder: String::new(),
            place: String::new(),
            here: true,
            occurrence: 0,
            words: Vec::new(),
            allow_once: false,
            reject_once: false,
        }
    }

    /// `serve`, with `inbox` as what waits.
    #[cfg(unix)]
    fn serve_items(
        term: &mut crate::terminal::Terminal,
        ctx: &Context,
        inbox: Vec<cellix_wire::InboxItem>,
    ) -> std::os::unix::net::UnixStream {
        serve_from(term, ctx, cellix_wire::MINOR, inbox)
    }

    /// `serve_items`, by a server of wire `minor`.
    #[cfg(unix)]
    fn serve_from(
        term: &mut crate::terminal::Terminal,
        ctx: &Context,
        minor: u16,
        inbox: Vec<cellix_wire::InboxItem>,
    ) -> std::os::unix::net::UnixStream {
        use crate::cellix_view::fake;
        use cellix_wire::{ServerMsg, Summary};
        use std::io::Write;
        let mut server = term.fake_link();
        let before = term.alerts_at();
        let said = [
            fake::welcome_at(&"a".repeat(32), minor),
            fake::frame(&fake::grid("code"), 1),
            ServerMsg::Summary(Summary {
                inbox,
                ..Summary::default()
            }),
        ];
        server.write_all(&fake::bytes(&said)).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while !(term.live() && term.alerts_at() != before) {
            term.tick(ctx);
            assert!(
                Instant::now() < until,
                "never back: {:?}",
                term.connection_state()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        server
    }

    /// Every command the window sent its server, read until it's quiet.
    #[cfg(unix)]
    fn commands(server: &mut std::os::unix::net::UnixStream) -> Vec<cellix_wire::WireCommand> {
        let mut out = Vec::new();
        while let Ok(cellix_wire::Incoming::Msg(bytes)) = cellix_wire::read(server) {
            if let Ok(cellix_wire::ClientMsg::Command(command)) = cellix_wire::decode(&bytes) {
                out.push(command);
            }
        }
        out
    }

    /// Presses the button that says `label` on the card of the workspace `named`, as the
    /// pointer does: the first such button under its name.
    #[cfg(unix)]
    fn press(app: &mut Desktop, ctx: &Context, button: (&str, &str)) {
        let pos = button_at(app, ctx, button);
        for pressed in [true, false] {
            paint(app, ctx, pointer(pos, pressed));
        }
    }

    /// The pointer at `pos`, pressing or letting go.
    #[cfg(unix)]
    fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
        let button = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![Event::PointerMoved(pos), button]
    }

    /// Where that button is.
    #[cfg(unix)]
    fn button_at(app: &mut Desktop, ctx: &Context, (named, label): (&str, &str)) -> Pos2 {
        let rows = paint(app, ctx, vec![]);
        let Some(&(_, card)) = rows.iter().find(|(s, _)| s == named) else {
            panic!("no card of {named} in {rows:?}")
        };
        let below = (rows.iter()).filter(|(s, at)| s == label && at.y > card.y);
        let Some(&(_, pos)) = below.min_by(|a, b| a.1.y.total_cmp(&b.1.y)) else {
            panic!("no {label} under {named} in {rows:?}")
        };
        pos
    }

    /// A row of what still waits, from a workspace's server, opens where it waits: Go to Tab
    /// brings its workspace forward and asks that workspace's own server, by the row's key, to
    /// open the tab it waits in, as Go to Tab does in the terminal. A row pressed while its
    /// workspace is away, as when the Mac slept, goes there once it's back, if it still
    /// waits; answered meanwhile, the workspace opens and says it has gone. A terminal's
    /// report has no keys, so its rows keep Open workspace (claude-1, batch 14).
    #[test]
    #[cfg(unix)]
    fn go_to_tab_opens_where_a_row_waits_once_its_workspace_is_back() {
        use cellix_wire::WireCommand;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = Desktop::load(dir.path().join("settings.json"), &ctx).unwrap();
        // Nothing is said to the system's notifications from a test.
        app.library.notify = false;
        let tab = |name: &str| {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            crate::Tab {
                entry: Bookmark {
                    name: name.into(),
                    directory: folder.display().to_string(),
                    kind: Kind::Local,
                    space: app.space.clone(),
                    ..Default::default()
                },
                client: crate::terminal::Terminal::fake_wire(&folder),
                shell: None,
                in_shell: false,
                shell_focus: false,
                disconnected: false,
            }
        };
        let (orchard, docs) = (tab("orchard"), tab("docs"));
        app.tabs.extend([orchard, docs]);
        let ask = "start:claude#1";
        // A wish to start another is asked by its card, which is what a press shows.
        const SHOWS: &str = "Show Question";
        let mut server = serve(&mut app.tabs[0].client, &ctx, &[ask]);
        let show = |app: &mut Desktop| {
            app.select(1);
            app.page = crate::Page::Notifications;
            app.notify(&ctx);
            let rows = paint(app, &ctx, vec![]);
            rows.into_iter().map(|w| w.0).collect::<Vec<String>>()
        };
        let words = show(&mut app);
        assert!(
            words.iter().any(|w| w == SHOWS) && !words.iter().any(|w| w == "Open workspace"),
            "{words:?}"
        );
        // Live: its workspace comes forward, and its server is asked at once.
        press(&mut app, &ctx, ("orchard", SHOWS));
        assert_eq!((app.current, app.page == crate::Page::Session), (0, true));
        assert_eq!(commands(&mut server), [WireCommand::Attend(ask.into())]);
        // Away, as when the Mac slept: the row is last known, and still goes there.
        app.tabs[0].client.fake_away();
        let words = show(&mut app);
        assert!(
            words.iter().any(|w| w == "Offline · last known"),
            "{words:?}"
        );
        press(&mut app, &ctx, ("orchard", SHOWS));
        assert_eq!(app.current, 0);
        assert_eq!(app.tabs[0].client.going_and_said(), (Some(ask), None));
        assert!(
            commands(&mut server).is_empty(),
            "nothing goes while it's away"
        );
        let mut back = serve(&mut app.tabs[0].client, &ctx, &[ask]);
        assert_eq!(commands(&mut back), [WireCommand::Attend(ask.into())]);
        assert_eq!(app.tabs[0].client.going_and_said(), (None, None));
        // Answered while it was away: it opens, says so, and asks its server nothing.
        app.tabs[0].client.fake_away();
        show(&mut app);
        press(&mut app, &ctx, ("orchard", SHOWS));
        let mut later = serve(&mut app.tabs[0].client, &ctx, &[]);
        assert_eq!(app.current, 0);
        assert!(commands(&mut later).is_empty());
        let gone = "That request is gone: it was answered or withdrawn.";
        assert_eq!(app.tabs[0].client.going_and_said(), (None, Some(gone)));
        // The person goes to another tab while it's away: it's let go, so the tab they're in
        // stays theirs when it's back.
        app.tabs[0].client.fake_away();
        let mut again = serve(&mut app.tabs[0].client, &ctx, &[ask]);
        app.tabs[0].client.fake_away();
        show(&mut app);
        press(&mut app, &ctx, ("orchard", SHOWS));
        app.select(1);
        assert_eq!(app.tabs[0].client.going_and_said().0, None);
        let mut quiet = serve(&mut app.tabs[0].client, &ctx, &[ask]);
        assert!(commands(&mut quiet).is_empty() && commands(&mut again).is_empty());
        // Or presses another workspace's row: that one opens, and the first is let go.
        let theirs = "start:codex#1";
        let mut docs = serve(&mut app.tabs[1].client, &ctx, &[theirs]);
        app.tabs[0].client.fake_away();
        show(&mut app);
        press(&mut app, &ctx, ("orchard", SHOWS));
        press(&mut app, &ctx, ("docs", SHOWS));
        assert_eq!(app.current, 1);
        assert_eq!(commands(&mut docs), [WireCommand::Attend(theirs.into())]);
        assert_eq!(app.tabs[0].client.going_and_said().0, None);
        let mut last = serve(&mut app.tabs[0].client, &ctx, &[ask]);
        assert!(
            commands(&mut last).is_empty(),
            "nothing jumps under them later"
        );
    }

    /// Two workspaces on this Mac, each with its server played by the test.
    #[cfg(unix)]
    fn two_workspaces(dir: &std::path::Path, ctx: &Context) -> Desktop {
        let mut app = Desktop::load(dir.join("settings.json"), ctx).unwrap();
        // Nothing is said to the system's notifications from a test.
        app.library.notify = false;
        for name in ["orchard", "docs"] {
            let folder = dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            app.tabs.push(crate::Tab {
                entry: Bookmark {
                    name: name.into(),
                    directory: folder.display().to_string(),
                    kind: Kind::Local,
                    space: app.space.clone(),
                    ..Default::default()
                },
                client: crate::terminal::Terminal::fake_wire(&folder),
                shell: None,
                in_shell: false,
                shell_focus: false,
                disconnected: false,
            });
        }
        app
    }

    /// The words under each workspace's name in the sidebar, by its name.
    #[cfg(unix)]
    type Lines = Vec<(String, String)>;
    /// The rectangles painted over the sidebar, with their fills.
    #[cfg(unix)]
    type Tints = Vec<(Rect, egui::Color32)>;

    /// The sidebar as it's drawn: the words under each workspace's name, by its name, and
    /// the tints over its rows, by the colour of what they're for.
    #[cfg(unix)]
    fn sidebar(app: &mut Desktop, ctx: &Context) -> (Lines, Tints) {
        app.notify(ctx);
        let words = crate::tests::painted(app, ctx, vec![]);
        let side: Vec<&(String, Pos2)> = words.iter().filter(|(_, at)| at.x < 263.).collect();
        let lines: Lines = (app.tabs.iter())
            .map(|tab| {
                let name = &tab.entry.name;
                let Some(&&(_, at)) = side.iter().find(|(t, _)| t == name) else {
                    panic!("no row for {name} in {side:?}")
                };
                // The line 18 points under the name, not its mark's question mark.
                let under = (side.iter())
                    .find(|(t, w)| t.chars().count() > 1 && w.y > at.y + 10. && w.y < at.y + 26.)
                    .map_or_else(String::new, |w| w.0.clone());
                (name.clone(), under)
            })
            .collect();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 720.))),
            ..Default::default()
        };
        let mut tints = Vec::new();
        let mut cut = Vec::new();
        fn flat(shape: Shape, into: &mut Vec<(Rect, egui::Color32)>, cut: &mut Vec<String>) {
            match shape {
                Shape::Vec(inner) => inner.into_iter().for_each(|s| flat(s, into, cut)),
                Shape::Rect(r) if r.rect.left() < 263. => into.push((r.rect, r.fill)),
                Shape::Text(t) if t.pos.x < 263. && t.galley.elided => {
                    cut.push(t.galley.text().to_owned());
                }
                _ => {}
            }
        }
        for clipped in crate::tests::headless(ctx, input, |ui| app.draw(ui)).shapes {
            flat(clipped.shape, &mut tints, &mut cut);
        }
        // A line is never drawn cut where its short words fit whole: cut, a finished turn
        // lost its age (the tour's review).
        for (name, under) in &lines {
            assert!(!cut.contains(under), "{name}'s line {under:?} is cut");
        }
        (lines, tints)
    }

    /// A workspace's row in the sidebar says what it wants, from the rows its Notifications
    /// show and in the words `want::line` gives every surface: what asks, the oldest agent
    /// named and the row tinted amber; a run that failed, tinted red; a finished turn, calm,
    /// until its workspace has been in front for two seconds, when its line and the bell's
    /// count drop it together while its Notifications row stays, as read; and nothing once all
    /// of it is answered (#171, the person's pick A).
    #[test]
    #[cfg(unix)]
    fn a_workspaces_row_says_what_it_wants_as_its_notifications_count_it() {
        use cellix_wire::InboxKind;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        let theme = cellix_components::theme::Theme::named(Some("dark"));
        let rgb =
            |cellix_render::Rgb(r, g, b): cellix_render::Rgb| egui::Color32::from_rgb(r, g, b);
        let amber = rgb(theme.approval).gamma_multiply(0.2);
        // The red its pill is filled with, not that of a removed line (#154).
        let red = rgb(cellix_components::want::Want::Failed.colour(&theme)).gamma_multiply(0.2);
        let tinted =
            |tints: &[(Rect, egui::Color32)], tone| tints.iter().filter(|t| t.1 == tone).count();
        let _orchard = serve_items(
            &mut app.tabs[0].client,
            &ctx,
            vec![
                waits(
                    InboxKind::Permission,
                    "ask:1",
                    "Claude asks to run cargo publish",
                    "Claude 2",
                    30,
                ),
                waits(
                    InboxKind::Question,
                    "ask:2",
                    "Codex asks: keep the old schema?",
                    "Codex",
                    90,
                ),
            ],
        );
        let _docs = serve_items(
            &mut app.tabs[1].client,
            &ctx,
            vec![waits(
                InboxKind::Finished,
                "done:1",
                "Claude 1 finished its turn",
                "",
                240,
            )],
        );
        // Nothing's in front: the Notifications page is.
        app.page = crate::Page::Notifications;
        let (lines, tints) = sidebar(&mut app, &ctx);
        let line = |lines: &[(String, String)], name: &str| {
            lines.iter().find(|l| l.0 == name).unwrap().1.clone()
        };
        let orchard = line(&lines, "orchard");
        assert!(
            ["Codex and 1 more need you", "Codex + 1 need you"].contains(&orchard.as_str()),
            "{lines:?}"
        );
        let docs = line(&lines, "docs");
        assert!(
            ["Claude 1 finished its turn · 4 min ago", "Done 4m ago"].contains(&docs.as_str()),
            "{lines:?}"
        );
        assert_eq!(
            (tinted(&tints, amber), tinted(&tints, red)),
            (1, 0),
            "{tints:?}"
        );
        assert_eq!(app.alert_count(), 3, "the bell counts what the rows say");
        // docs comes to the front: two seconds later its finished turn is seen, and goes from
        // its line and the bell together.
        app.select(1);
        app.page = crate::Page::Session;
        sidebar(&mut app, &ctx);
        assert_eq!(app.alert_count(), 3, "not seen at once");
        std::thread::sleep(Duration::from_millis(2100));
        let (lines, _) = sidebar(&mut app, &ctx);
        assert!(!line(&lines, "docs").contains("finished"), "{lines:?}");
        assert_eq!(app.alert_count(), 2);
        // Desktop knows only that the workspace was in front, not that the agent's tab was:
        // the finished turn stays on the Notifications page, no longer counted as new, until
        // the person clears or opens it (claude-1).
        let page: Vec<String> = paint(&mut app, &ctx, vec![])
            .into_iter()
            .map(|w| w.0)
            .collect();
        assert!(
            page.iter().any(|w| w == "Claude 1 finished its turn")
                && page.iter().any(|w| w == "2 unread"),
            "{page:?}"
        );
        // In orchard the asks are answered, and a run fails: red, and said.
        app.tabs[0].client.fake_away();
        let _orchard = serve_items(
            &mut app.tabs[0].client,
            &ctx,
            vec![waits(
                InboxKind::TestFailed,
                "tests",
                "1 of 14 tests failed · refunds::rejects_twice",
                "",
                20,
            )],
        );
        let (lines, tints) = sidebar(&mut app, &ctx);
        let orchard = line(&lines, "orchard");
        // Where the whole line doesn't fit, it gives up its clauses from the right before it
        // says only "Failed" (the tour's review).
        assert!(orchard.starts_with("1 of 14 tests failed"), "{lines:?}");
        assert_eq!(
            (tinted(&tints, amber), tinted(&tints, red)),
            (0, 1),
            "{tints:?}"
        );
        // It passes: the row says what it said before, untinted.
        app.tabs[0].client.fake_away();
        let _orchard = serve_items(&mut app.tabs[0].client, &ctx, vec![]);
        let (lines, tints) = sidebar(&mut app, &ctx);
        assert!(!line(&lines, "orchard").contains("failed"), "{lines:?}");
        assert_eq!(
            (tinted(&tints, amber), tinted(&tints, red)),
            (0, 0),
            "{tints:?}"
        );
    }

    /// Dismiss on a card lets go of the request in its workspace too: the bar, the bell, the
    /// row and the card go together, and the agent's next ask shows again in all of them. The
    /// bar had gone on saying "An agent needs you (3)" over three that Desktop alone hid (the
    /// person's photo, #287). The real server, an agent's stand-in, and Desktop's own reading.
    #[test]
    #[cfg(unix)]
    #[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
    fn a_dismiss_in_desktop_leaves_the_workspaces_bar_too() {
        #[cfg(feature = "cli-smoke")]
        dismissed_for_real();
    }

    #[cfg(all(unix, feature = "cli-smoke"))]
    fn dismissed_for_real() {
        use cellix_wire::{ClientMsg, Input, Key, Mods};
        let _serial = crate::quit::SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let home = dir.path().canonicalize().unwrap();
        let (project, bin) = (home.join("project"), home.join("bin"));
        std::fs::create_dir(&project).unwrap();
        std::fs::create_dir(&bin).unwrap();
        let cli = crate::tests::repo_cli();
        let _served = crate::tests::Served::new(&cli, &[&project])
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join("cache"));
        // Says what the test puts in `say`: that it asks, or that it works again.
        crate::bootstrap::tests::executable(
            &bin,
            "codex",
            r#"
echo "agent-ready"
while [ -d "$HOME" ] && [ ! -e "$HOME/done" ]; do
  if [ -e "$HOME/say" ]; then cat "$HOME/say"; rm -f "$HOME/say"; fi
  sleep 0.05
done"#,
        );
        crate::bootstrap::tests::executable(
            &bin,
            "cellix",
            &format!(
                r#"
export HOME='{home}' PATH='{home}/bin:/usr/bin:/bin' TMPDIR='{home}'
export XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/cache" CELLIX_SHELL_PATH=read CELLIX_APART=session
exec '{cli}' "$@""#,
                home = home.display(),
                cli = cli.display()
            ),
        );
        crate::TEST_CLI.with(|cli| *cli.borrow_mut() = Some(bin.join("cellix")));
        let ctx = Context::default();
        let mut app = Desktop::load(home.join("desktop.json"), &ctx).unwrap();
        app.library.notify = false;
        app.open(
            Bookmark {
                name: "orchard".into(),
                space: app.space.clone(),
                directory: project.display().to_string(),
                ..Default::default()
            },
            None,
        );
        fn text(app: &Desktop) -> String {
            app.tabs[0].client.shown_text()
        }
        let until = |app: &mut Desktop, what: &str, met: &dyn Fn(&Desktop) -> bool| {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                app.tabs[0].client.tick(&ctx);
                app.notify(&ctx);
                if app.tabs[0].client.live() && met(app) {
                    return;
                }
                assert!(
                    Instant::now() < end,
                    "never {what}: bell {}, line {:?}\n{}\n{}",
                    app.alert_count(),
                    app.alerts.line(&app.tabs[0].entry),
                    text(app),
                    app.tabs[0].client.diagnostics()
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let said = |words: &'static str| move |app: &Desktop| text(app).contains(words);
        let key = |app: &mut Desktop, key, (ctrl, shift)| {
            let input = Input::Key {
                key,
                mods: Mods {
                    ctrl,
                    shift,
                    ..Default::default()
                },
                repeat: false,
            };
            let view = app.tabs[0].client.visual_view().unwrap();
            assert!(view.send(&ClientMsg::Input(input)));
        };
        until(&mut app, "live", &|app| {
            app.tabs[0].client.client_state().is_some() && !text(app).is_empty()
        });
        key(&mut app, Key::Char('p'), (true, true));
        until(&mut app, "the palette", &said("Type to search"));
        let view = app.tabs[0].client.visual_view().unwrap();
        assert!(view.send(&ClientMsg::Input(Input::Text("Open Codex".into()))));
        until(&mut app, "the command", &said("Open Codex"));
        key(&mut app, Key::Enter, (false, false));
        until(&mut app, "the agent", &said("agent-ready"));
        // Back to the file: the foot says how while the agent has the keyboard, once, in the
        // place of the words that one needs you.
        key(&mut app, Key::Char('`'), (true, false));
        until(&mut app, "back at the file", &|app| {
            !text(app).contains("back to the file")
        });
        let say = |state: &str| {
            let words = format!("\x1b]7501;state={state}:app=codex\x07");
            std::fs::write(home.join("saying"), words).unwrap();
            std::fs::rename(home.join("saying"), home.join("say")).unwrap();
        };
        let asks = |app: &Desktop| {
            text(app).contains("An agent needs you (1)")
                && app.alert_count() == 1
                && app.alerts.line(&app.tabs[0].entry).is_some()
        };
        let quiet = |app: &Desktop| {
            !text(app).contains("needs you")
                && app.alert_count() == 0
                && app.alerts.line(&app.tabs[0].entry).is_none()
        };
        for answered_first in [false, true] {
            app.page = crate::Page::Notifications;
            say("blocked");
            until(&mut app, "asking everywhere", &asks);
            press(&mut app, &ctx, ("orchard", "Dismiss"));
            if answered_first {
                // Answered at once after the Dismiss.
                say("working");
            }
            until(&mut app, "let go of everywhere", &quiet);
            // It stays let go of while the agent asks on: past what a late summary may hold.
            let end = Instant::now() + LETTING_GO + Duration::from_millis(300);
            while Instant::now() < end {
                until(&mut app, "still let go of", &quiet);
            }
            if !answered_first {
                say("working");
                until(&mut app, "heard", &|_| !home.join("say").exists());
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        // And a new ask from the same agent is one.
        say("blocked");
        until(&mut app, "asking again", &asks);
        std::fs::write(home.join("done"), "").unwrap();
        app.tabs[0].client.disconnect();
        crate::TEST_CLI.with(|cli| *cli.borrow_mut() = None);
    }

    /// Dismiss names the request and which time it was noted, so nothing come since goes with
    /// it. One its server can't take, as from before 1.34, stays, and its card says so; one
    /// pressed while the workspace is away shows again if it still stands once it's back; and
    /// another request under the same key shows though the first was let go of (#287).
    #[test]
    #[cfg(unix)]
    fn a_dismiss_claims_only_what_the_workspaces_server_was_told() {
        use cellix_wire::{InboxKind, WireCommand};
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        app.page = crate::Page::Notifications;
        let ask = |occurrence: u64, title: &str| cellix_wire::InboxItem {
            occurrence,
            ..waits(InboxKind::Permission, "ask:1", title, "Claude", 5)
        };
        let publish = "Claude asks to run cargo publish";
        let told = |occurrence| WireCommand::DismissShown {
            key: "ask:1".into(),
            occurrence,
        };
        let mut server = serve_items(&mut app.tabs[0].client, &ctx, vec![ask(7, publish)]);
        app.notify(&ctx);
        assert_eq!(app.alert_count(), 1);
        press(&mut app, &ctx, ("orchard", "Dismiss"));
        assert_eq!(commands(&mut server), [told(7)]);
        assert_eq!(app.alert_count(), 0);
        // The agent asks something else at once, under the same key.
        app.tabs[0].client.fake_away();
        let other = ask(8, "Claude asks to run rm -rf target");
        let mut server = serve_items(&mut app.tabs[0].client, &ctx, vec![other]);
        app.notify(&ctx);
        assert_eq!(app.alert_count(), 1, "another request");
        // Dismissed while it's away, and still asked once it's back.
        app.tabs[0].client.fake_away();
        app.notify(&ctx);
        press(&mut app, &ctx, ("orchard", "Dismiss"));
        assert!(commands(&mut server).is_empty());
        let cards = |app: &mut Desktop| {
            let rows = paint(app, &ctx, vec![]);
            rows.into_iter().map(|w| w.0).collect::<Vec<String>>()
        };
        assert!(!cards(&mut app).iter().any(|w| w == "Dismiss"));
        let other = ask(8, "Claude asks to run rm -rf target");
        let _server = serve_items(&mut app.tabs[0].client, &ctx, vec![other]);
        app.notify(&ctx);
        assert!(
            cards(&mut app).iter().any(|w| w.contains("rm -rf target")),
            "it still stands there"
        );
        assert!(app.alerts.line(&app.tabs[0].entry).is_some());
        assert_eq!(app.alert_count(), 1, "unread, as it was");
        // One read before its Dismiss comes back read.
        app.alerts.sources[0].rows[0].mark_read();
        app.tabs[0].client.fake_away();
        app.notify(&ctx);
        press(&mut app, &ctx, ("orchard", "Dismiss"));
        let other = ask(8, "Claude asks to run rm -rf target");
        let _server = serve_items(&mut app.tabs[0].client, &ctx, vec![other]);
        app.notify(&ctx);
        assert!(cards(&mut app).iter().any(|w| w.contains("rm -rf target")));
        assert_eq!(app.alert_count(), 0, "read, as it was");
        // A server from before 1.34 isn't asked, and the card says it still stands.
        let old = cellix_wire::STOP_CHECKED_SINCE - 1;
        let mut server = serve_from(&mut app.tabs[1].client, &ctx, old, vec![ask(0, publish)]);
        app.notify(&ctx);
        press(&mut app, &ctx, ("docs", "Dismiss"));
        assert!(commands(&mut server).is_empty());
        let words = cards(&mut app);
        assert!(words.iter().any(|w| w == NOT_DISMISSED), "{words:?}");
        assert!(words.iter().any(|w| w == publish), "{words:?}");
        assert!(app.alerts.line(&app.tabs[1].entry).is_some());
        assert_eq!(app.alert_count(), 1, "still unread");
    }

    /// News from a server too old to be told goes from this Desktop alone, which the page says,
    /// and the next under its key shows; where the server could take the Dismiss and it
    /// couldn't be sent, whatever it was stays as it was, and says why (#287).
    #[test]
    #[cfg(unix)]
    fn news_dismissed_here_alone_says_so_and_a_failed_dismiss_changes_nothing() {
        use cellix_wire::InboxKind;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        app.page = crate::Page::Notifications;
        let old = cellix_wire::STOP_CHECKED_SINCE - 1;
        let answer = "Codex answered your comment";
        for kind in [InboxKind::Reply, InboxKind::TestFailed] {
            app.alerts = Center::default();
            let item = |ago| waits(kind, "one", answer, "", ago);
            app.tabs[0].client.fake_away();
            let mut server = serve_from(&mut app.tabs[0].client, &ctx, old, vec![item(60)]);
            app.notify(&ctx);
            assert_eq!(app.alert_count(), 1, "{kind:?}");
            press(&mut app, &ctx, ("orchard", "Dismiss"));
            assert!(commands(&mut server).is_empty());
            let words = paint(&mut app, &ctx, vec![]);
            let says =
                |words: &[(String, Pos2)], what: &str| words.iter().any(|w| w.0.contains(what));
            assert!(says(&words, HERE_ONLY), "{words:?}");
            assert!(!says(&words, answer), "{words:?}");
            assert_eq!(app.alert_count(), 0, "{kind:?}");
            // It says the same again, and then another comes.
            for (ago, count) in [(61, 0), (0, 1)] {
                app.tabs[0].client.fake_away();
                let _server = serve_from(&mut app.tabs[0].client, &ctx, old, vec![item(ago)]);
                app.notify(&ctx);
                assert_eq!(app.alert_count(), count, "{kind:?} from {ago} s ago");
            }
        }
        for kind in [
            InboxKind::Reply,
            InboxKind::TestFailed,
            InboxKind::Permission,
        ] {
            for read in [false, true] {
                app.alerts = Center::default();
                app.tabs[0].client.fake_away();
                let item = waits(kind, "one", answer, "", 5);
                let _server = serve_items(&mut app.tabs[0].client, &ctx, vec![item]);
                app.notify(&ctx);
                let row = &mut app.alerts.sources[0].rows[0];
                if read {
                    row.mark_read();
                }
                row.dismiss_pressed(Dismissed::Failed, Instant::now());
                assert_eq!(app.alert_count(), usize::from(!read), "{kind:?}");
                let words = paint(&mut app, &ctx, vec![]);
                assert!(words.iter().any(|w| w.0 == answer), "{words:?}");
                assert!(words.iter().any(|w| w.0 == NOT_SENT), "{words:?}");
            }
        }
    }

    /// A server that doesn't say which time it noted a request, from before 1.34: another
    /// question under the same key is told by its kind and words, and is unread, with no word
    /// of a Dismiss the last one had; the same one said again is quiet, and stays the same as
    /// the server comes to say its occurrence. And a hundred of news never push out the one
    /// request that needs the person (codex-review, #287).
    #[test]
    fn another_question_from_an_old_server_inherits_nothing() {
        let lab = bookmark("");
        let start = Instant::now();
        let ask = |title: &str, occurrence: u64| Item {
            title: title.into(),
            occurrence,
            ..item("a", true)
        };
        let mut center = Center::default();
        let mut at = start;
        let mut hear = |center: &mut Center, item: Item| {
            at += Duration::from_secs(1);
            center.sync(&lab, &[item], Some(at), true);
        };
        hear(&mut center, ask("Codex asks to run cargo publish", 0));
        let row = &mut center.sources[0].rows[0];
        row.mark_read();
        row.dismiss_pressed(Dismissed::Unknown, start);
        assert_eq!(row.refused, Some(NOT_DISMISSED));
        // The same, and then the same with its occurrence known.
        for occurrence in [0, 7] {
            hear(
                &mut center,
                ask("Codex asks to run cargo publish", occurrence),
            );
            assert_eq!(center.unread(), 0, "{occurrence}");
            assert!(center.sources[0].rows[0].refused.is_some());
        }
        hear(&mut center, ask("Codex asks to run cargo publish", 0));
        hear(&mut center, ask("Codex asks to run rm -r target", 0));
        assert_eq!(center.unread(), 1, "another question");
        assert_eq!(center.sources[0].rows[0].refused, None);
        assert_eq!(center.sources[0].rows.len(), 1);
    }

    #[test]
    #[cfg(unix)]
    fn a_hundred_of_news_leave_the_request_that_waits() {
        use cellix_wire::InboxKind;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        let asks = "Claude asks to run cargo publish";
        let mut inbox = vec![waits(InboxKind::Permission, "ask:1", asks, "Claude", 900)];
        inbox.extend((0..100).map(|n| {
            let key = format!("done:{n}");
            waits(InboxKind::Finished, &key, "Codex finished its turn", "", 5)
        }));
        let _server = serve_items(&mut app.tabs[0].client, &ctx, inbox);
        app.notify(&ctx);
        assert_eq!(
            app.alert_count(),
            100,
            "a hundred in all, the request first"
        );
        let rows = &app.alerts.sources[0].rows;
        assert!(rows.iter().any(|r| r.item.title == asks && r.current));
        let line = app.alerts.line(&app.tabs[0].entry).unwrap();
        assert_eq!(line.want, cellix_components::want::Want::Approval);
    }

    /// A press on a card is on what it showed as the button went down: another request come in
    /// its place before it's let go is neither dismissed, read nor opened, though it stands on
    /// the same spot under the same key (codex-review, #287).
    #[test]
    #[cfg(unix)]
    fn a_press_on_a_card_never_lands_on_what_came_since() {
        use crate::cellix_view::fake;
        use cellix_wire::{InboxKind, ServerMsg, Summary};
        use std::io::Write;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        let ask = |occurrence: u64, title: &str| cellix_wire::InboxItem {
            occurrence,
            ..waits(InboxKind::Permission, "ask:1", title, "Claude", 5)
        };
        let next = "Claude asks to run rm -rf target";
        for label in ["Dismiss", "Mark read", GO_TO_TAB] {
            app.alerts = Center::default();
            app.page = crate::Page::Notifications;
            app.tabs[0].client.fake_away();
            let first = ask(7, "Claude asks to run cargo publish");
            let mut server = serve_items(&mut app.tabs[0].client, &ctx, vec![first]);
            app.notify(&ctx);
            let pos = button_at(&mut app, &ctx, ("orchard", label));
            paint(&mut app, &ctx, pointer(pos, true));
            // The agent asks something else while the button is down.
            let before = app.tabs[0].client.alerts_at();
            let summary = ServerMsg::Summary(Summary {
                inbox: vec![ask(8, next)],
                ..Summary::default()
            });
            server.write_all(&fake::bytes(&[summary])).unwrap();
            let until = Instant::now() + Duration::from_secs(10);
            while app.tabs[0].client.alerts_at() == before {
                app.tabs[0].client.tick(&ctx);
                assert!(Instant::now() < until, "{label}: never heard");
                std::thread::sleep(Duration::from_millis(5));
            }
            app.notify(&ctx);
            assert_eq!(
                button_at(&mut app, &ctx, ("orchard", label)),
                pos,
                "{label}"
            );
            let words = paint(&mut app, &ctx, pointer(pos, false));
            assert!(words.iter().any(|w| w.0 == next), "{label}: {words:?}");
            assert!(commands(&mut server).is_empty(), "{label}");
            assert_eq!(app.alert_count(), 1, "{label}: unread");
            assert!(app.page == crate::Page::Notifications, "{label}");
            // Pressed anew, it's the one shown.
            if label == "Dismiss" {
                press(&mut app, &ctx, ("orchard", label));
                let told = cellix_wire::WireCommand::DismissShown {
                    key: "ask:1".into(),
                    occurrence: 8,
                };
                assert_eq!(commands(&mut server), [told]);
            }
        }
    }

    /// Every kind a workspace's summary can hold, two seconds and more in front of the person:
    /// the row's line stays only for what an agent stands still for, or a run that failed; the
    /// bell keeps what still waits on the person and an answer they haven't read; and the page
    /// has it under Needs you only where it does (#287).
    #[test]
    #[cfg(unix)]
    fn each_kind_reads_the_same_on_the_row_the_bell_and_the_page() {
        use cellix_wire::InboxKind as Wire;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        // The kind, whether it needs the person, whether its line and its count outlast being
        // seen in front.
        let kinds = [
            (Wire::Permission, true, true, 1),
            (Wire::Question, true, true, 1),
            (Wire::Plan, true, true, 1),
            (Wire::Reply, false, true, 1),
            (Wire::Finished, false, false, 0),
            (Wire::TestFailed, false, true, 1),
            (Wire::Context, false, false, 0),
            (Wire::Clash, false, false, 0),
        ];
        for (kind, needs, line, count) in kinds {
            app.tabs[0].client.fake_away();
            app.alerts = Center::default();
            let item = waits(kind, "one", "Something happened", "", 5);
            let _server = serve_items(&mut app.tabs[0].client, &ctx, vec![item]);
            let entry = app.tabs[0].entry.clone();
            app.notify(&ctx);
            assert_eq!(app.alert_count(), 1, "{kind:?}");
            assert!(app.alerts.line(&entry).is_some(), "{kind:?}");
            let now = Instant::now();
            app.alerts.in_front(Some(&entry), now);
            app.alerts.in_front(Some(&entry), now + SEEN);
            assert_eq!(app.alert_count(), count, "{kind:?}");
            assert_eq!(app.alerts.line(&entry).is_some(), line, "{kind:?}");
            app.page = crate::Page::Notifications;
            let words = paint(&mut app, &ctx, vec![]);
            assert_eq!(words.iter().any(|w| w.0 == "Needs you"), needs, "{kind:?}");
        }
    }

    /// A row of a session no agent here is known to be says that it lists them, as the terminal's
    /// does, never that it goes to a tab (codex-review on #347).
    #[test]
    fn a_row_of_an_earlier_session_says_it_lists_the_agents() {
        assert_eq!(opens(Some("runs:12"), "Finished", false), "Show Agents");
        assert_eq!(opens(Some("ended:12"), "Finished", false), "Show Agents");
        assert_eq!(
            opens(Some("stopped-since:1-2"), "Finished", true),
            "Show to Resume"
        );
        assert_eq!(opens(Some("kernel:7"), "Finished", true), "Open Notebook");
        assert_eq!(opens(Some("done:a"), "Finished", false), GO_TO_TAB);
        assert_eq!(opens(Some("done:a"), "Reply", false), OPEN_THREAD);
        assert_eq!(opens(None, "Reply", false), "Open workspace");
    }

    /// Under a kernel's note stand its process and where to end it, whole, so two of one
    /// notebook are told apart (#322).
    #[cfg(unix)]
    #[test]
    fn a_kernels_card_shows_its_process() {
        use cellix_wire::InboxKind as Wire;
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = two_workspaces(dir.path(), &ctx);
        let title = "The kernel of analysis.ipynb may still run";
        let note = |key, says| waits(Wire::Finished, key, title, says, 5);
        let says = [
            "Process 41 wasn't seen to end",
            "Process 42 wasn't seen to end",
        ];
        let items = vec![note("kernel:a-1", says[0]), note("kernel:a-2", says[1])];
        let _server = serve_items(&mut app.tabs[0].client, &ctx, items);
        app.notify(&ctx);
        app.page = crate::Page::Notifications;
        let words = paint(&mut app, &ctx, vec![]);
        for says in says {
            assert!(words.iter().any(|w| w.0 == says), "{says}: {words:?}");
        }
    }

    /// A row whose agent's tab isn't known says that it lists the agents, and a wish to start
    /// another that it shows its question, tab or none: what the workspace does at the press.
    #[test]
    fn a_row_without_a_known_tab_never_says_it_goes_to_one() {
        for key in [
            "ask:a",
            "done:a",
            "compacting:a",
            "context:1-2",
            "clash:port:3000",
        ] {
            assert_eq!(opens(Some(key), "Question", false), GO_TO_TAB, "{key}");
            assert_eq!(opens(Some(key), "Question", true), "Show Agents", "{key}");
        }
        for unknown in [false, true] {
            let start = opens(Some("start:helper#1"), "Permission", unknown);
            assert_eq!(start, "Show Question");
        }
        assert_eq!(opens(Some("reply:1"), "Reply", false), OPEN_THREAD);
        assert_eq!(opens(None, "Question", true), "Open workspace");
    }
}
