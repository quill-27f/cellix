//! The desktop inbox receives snapshots, never commands. Reading a notification
//! here cannot approve, dismiss, or otherwise act on a remote agent's request.
use super::{Bookmark, Desktop, Kind};
use egui::{Context, RichText, Ui};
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
                    pending: item.age <= 30,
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
    sources: Vec<Source>,
    last_sent: Option<Instant>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Center {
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

    // One generic notification for a burst across all Spaces. No workspace
    // names, remote titles, hostnames or terminal text reach the lock screen.
    fn due(&mut self, now: Instant, enabled: bool) -> Option<&'static str> {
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
        let mut any = false;
        let mut needs = false;
        for row in self.sources.iter_mut().flat_map(|s| &mut s.rows) {
            if std::mem::take(&mut row.pending) && row.age(now) <= 60 {
                any = true;
                needs |= row.item.needs;
            }
        }
        if !enabled || !any {
            return None;
        }
        self.last_sent = Some(now);
        Some(if needs {
            "An agent needs your attention."
        } else {
            "New agent activity."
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
        _ => "Activity",
    }
}

impl Desktop {
    pub(super) fn notify(&mut self, ctx: &Context) {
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
                    let _ = notify_rust::Notification::new()
                        .summary("Cellix")
                        .body(body)
                        .show();
                })
                .ok();
        }
    }

    pub(super) fn alert_count(&self) -> usize {
        self.alerts.unread()
    }

    pub(super) fn notifications(&mut self, ui: &mut Ui) {
        ui.heading("Notifications");
        ui.horizontal_wrapped(|ui| {
            let count = self.alert_count();
            ui.weak(format!("All machines  ·  {count} unread"));
            if ui.button("Mark all as read").clicked() {
                self.alerts.mark_all_read();
            }
            if ui.button("Back").clicked() {
                self.back();
            }
        });
        ui.add_space(12.);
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
            ui.label("No notifications");
            ui.weak("Updates from open local and SSH workspaces will appear here.");
            return;
        }
        rows.sort_by_key(|(group, elapsed, _, _)| (*group, *elapsed));
        let mut section = None;
        let mut jump = None;
        for (group, elapsed, entry, row) in rows {
            if section != Some(group) {
                section = Some(group);
                ui.add_space(8.);
                ui.strong(["Needs you", "Updates", "Offline · last known", "Earlier"][group]);
                ui.separator();
            }
            ui.push_id(
                (entry.destination(), &entry.directory, row.item.id.clone()),
                |ui| {
                    ui.add_space(4.);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&entry.name);
                        ui.label(format!("{}  /  {}", entry.destination(), entry.directory))
                            .on_hover_text(&entry.directory);
                        ui.weak(age(elapsed));
                    });
                    let text = RichText::new(title(&row.item.title));
                    ui.label(if row.read { text } else { text.strong() });
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(category(&row.item.kind));
                        if ui.small_button("Open workspace").clicked() {
                            row.mark_read();
                            jump = Some(entry.clone());
                        }
                        if !row.read && ui.small_button("Mark read").clicked() {
                            row.mark_read();
                        }
                        if ui.small_button("Dismiss").clicked() {
                            row.dismiss();
                        }
                    });
                    ui.add_space(5.);
                    ui.separator();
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
            needs,
            title: "Confidential project".into(),
            kind: if needs { "Plan" } else { "TestFailed" }.into(),
            age: 0,
        }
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

    #[test]
    fn private_system_alerts_coalesce_and_ignored_events_never_replay() {
        let mut center = Center::default();
        let now = Instant::now();
        let remote = bookmark("private-host");
        center.sync(&remote, &[item("1", false)], Some(now), true);
        assert_eq!(center.due(now, true), Some("New agent activity."));
        let next = now + Duration::from_secs(1);
        center.sync(
            &remote,
            &[item("2", false), item("3", true)],
            Some(next),
            true,
        );
        assert_eq!(center.due(next, true), None);
        assert_eq!(
            center.due(now + GAP, true),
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
