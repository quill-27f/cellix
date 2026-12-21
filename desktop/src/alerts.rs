//! The desktop inbox receives snapshots, never commands. Reading a notification
//! here cannot approve, dismiss, or otherwise act on a remote agent's request.
use super::{
    Bookmark, Desktop, Kind,
    chrome::{Icon, draw},
};
use egui::{Align, Button, Context, Frame, Label, Layout, RichText, Sense, Stroke, Ui, vec2};
use serde::Deserialize;
use std::time::{Duration, Instant};

const HISTORY: usize = 64;
const GAP: Duration = Duration::from_secs(5);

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
}

struct Row {
    item: Item,
    received: Instant,
    current: bool,
    read: bool,
    dismissed: bool,
    pending: bool,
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
        self.mark_read();
        self.dismissed = true;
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
                row.item = item.clone();
                row.received = at;
                row.current = true;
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
    last_sent: Option<Instant>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Center {
    #[cfg(all(feature = "visual", unix))]
    pub(super) fn preview(&mut self, entries: &[Bookmark]) {
        self.preview = true;
        // One of each that a notification wants of the person (#127): leave to give and a
        // question to answer, in this Mac's workspace; a failed run; a finished turn.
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
            &[("Finished", "Claude Code finished its turn", 720, false)],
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
                })
                .collect();
            self.sync(&entries[at], &items, Some(Instant::now()), true);
        }
        self.sources[2].rows[0].mark_read();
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
    /// the person: everything but a request that's current.
    fn finished(row: &Row) -> bool {
        !row.dismissed && !(row.item.needs && row.current)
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
fn approval_colour(ui: &Ui) -> egui::Color32 {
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
fn want_pill(ui: &mut Ui, kind: &str) -> egui::Response {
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
    let want = Want::of_kind(kind);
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

/// A kind's shape, so the four differ without colour: a ring round a dot, a question mark, a
/// cross, a tick.
fn shape(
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
        Want::Question => {
            p.circle_filled(at, r, ink);
            p.text(
                at,
                egui::Align2::CENTER_CENTER,
                "?",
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
        let enabled = self.library.notify && !ctx.input(|i| i.focused);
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
        for (group, elapsed, entry, row) in rows {
            if section != Some(group) {
                section = Some(group);
                ui.add_space(12.);
                let heading = ["Needs you", "Updates", "Offline · last known", "Earlier"][group];
                ui.label(RichText::new(heading).size(14.).strong());
                ui.add_space(2.);
            }
            ui.push_id(
                (entry.machine_key(), &entry.directory, row.item.id.clone()),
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
                                want_pill(ui, &row.item.kind)
                                    .on_hover_text(category(&row.item.kind));
                                ui.add(
                                    Label::new(RichText::new(title(&row.item.title)).size(15.))
                                        .truncate(),
                                );
                            });
                            ui.add_space(3.);
                            ui.horizontal_wrapped(|ui| {
                                // The pills Open and Stop are on the Ports tab: one button
                                // shape in Desktop, the first the accent's, the others quiet.
                                ui.spacing_mut().interact_size.y = CARD_BUTTON_H;
                                ui.spacing_mut().button_padding = vec2(12., 3.);
                                let pill = CARD_BUTTON_H / 2.;
                                let open =
                                    Button::new(RichText::new("Open workspace").color(accent))
                                        .fill(accent.gamma_multiply(0.12))
                                        .corner_radius(pill);
                                if ui.add(open).clicked() {
                                    row.mark_read();
                                    jump = Some(entry.clone());
                                }
                                if !row.read
                                    && ui
                                        .add(Button::new("Mark read").corner_radius(pill))
                                        .clicked()
                                {
                                    row.mark_read();
                                }
                                if ui.add(Button::new("Dismiss").corner_radius(pill)).clicked() {
                                    row.dismiss();
                                }
                            });
                        });
                },
            );
        }
        if let Some(entry) = jump
            && let Some(index) = self.tabs.iter().position(|t| t.entry.same_target(&entry))
        {
            self.tabs[index].in_shell = false;
            self.select(index);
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
}
