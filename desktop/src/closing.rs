//! Close only the clients selected at confirmation time. A live editor must
//! acknowledge its own quit. In particular a lost link is never approval.
use super::*;
use std::time::{Duration, Instant};
use terminal::QuitResult;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Scope {
    #[default]
    Workspace,
    Machine,
    Window,
}

#[derive(Default)]
pub(super) struct Closing {
    pub scope: Scope,
    pub targets: Vec<Bookmark>,
    keep: bool,
    /// The system goes down and nothing is known to run: asked to keep all the same, as a
    /// workspace may have started an agent this moment that Desktop hasn't heard of, and a Stop
    /// it refuses for that would cancel the logout (#347).
    unsure: bool,
    /// Those that then said they do hold something: only they open again at the next start.
    holding: Vec<Bookmark>,
    /// What the question showed each workspace's Stop would end, by its token: a Stop sends
    /// it back, and the workspace ends only that (Codex's third look at #107, 6).
    shown: Vec<(Bookmark, String)>,
    /// The question as it was last drawn: a press answers that one, never one that came in the
    /// update that took the press (Codex's fourth look at #107, 4).
    pub seen: Option<Question>,
    restart: bool,
    waiting: Option<Instant>,
    #[cfg(target_os = "macos")]
    saving: Option<Instant>,
    #[cfg(target_os = "macos")]
    deferred: Option<String>,
    // What to reopen after a Keep Running quit of the whole window.
    kept: Option<Kept>,
    /// Why a workspace's server let the Stop go, nothing stopped: the question is asked again
    /// saying so, never dropped unsaid (claude-5 on the Keep Running test).
    pub refused: Option<String>,
}

/// A workspace's Stop as the question shows it: its token, and what it ends by name.
type Shown = (String, Vec<String>);

/// What the close question shows: each workspace's Stop list with its token, and which
/// answers and notes it offers. Compared whole, so any change makes it a new question.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Question {
    /// With which of them may run on, as the question says under that workspace: in one list for
    /// all, one workspace's agent stood for another's of its name (codex-review on #347's gate).
    stops: Vec<(Bookmark, Option<Shown>, Vec<cellix_wire::MayRunOn>)>,
    keep: bool,
    jobs: bool,
    dirty: bool,
    ended: bool,
}

struct Kept {
    tabs: Vec<(Bookmark, Option<String>)>,
    selected: usize,
    split: Option<[usize; 2]>,
    divider: Option<f32>,
}

impl Kept {
    /// Only the tabs of `holding`, if any: one that was empty doesn't come back by itself.
    fn only(mut self, holding: &[Bookmark]) -> Option<Self> {
        let front = self.tabs.get(self.selected).map(|(entry, _)| entry.clone());
        let all = self.tabs.len();
        self.tabs.retain(|(entry, _)| holding.contains(entry));
        if self.tabs.len() < all {
            // Its two halves are places in the list there was.
            self.split = None;
        }
        self.selected = (self.tabs.iter())
            .position(|(entry, _)| Some(entry) == front.as_ref())
            .unwrap_or(0);
        (!self.tabs.is_empty()).then_some(self)
    }
}

impl Desktop {
    pub(super) fn restarting_allowed(&self) -> bool {
        self.closing.targets.is_empty() && !self.system_quit && !self.saving_browser()
    }

    pub(super) fn restart_now(&mut self, ctx: &Context) {
        self.save_changes();
        if self.saved != self.library {
            return;
        }
        if self.tabs.is_empty() {
            #[cfg(target_os = "macos")]
            if browser::remote::offline_changes() {
                self.closing.scope = Scope::Window;
                self.closing.restart = true;
                self.closing.saving = Some(Instant::now());
                ctx.request_repaint();
                return;
            }
            self.finish_restart(ctx);
        } else {
            self.closing.scope = Scope::Window;
            self.closing.restart = true;
            self.confirm_close(ctx, true);
        }
    }

    fn finish_restart(&mut self, ctx: &Context) {
        // Persist Keep Running before another process reads desktop.json.
        self.save_changes();
        let launch = if self.saved == self.library {
            self.updates.relaunch()
        } else {
            Err(std::io::Error::other("Could not save the open workspaces."))
        };
        match launch {
            Ok(()) => {
                #[cfg(target_os = "macos")]
                browser::remote::shutdown();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(error) => {
                self.library.kept = false;
                self.restore();
                self.error = format!("Could not restart Desktop. {error}");
            }
        }
    }

    pub(super) fn ask_close(&mut self, scope: Scope) {
        if self.tabs.is_empty() || !self.closing.targets.is_empty() {
            return;
        }
        self.closing.scope = scope;
        self.closing.seen = None;
        self.closing.refused = None;
        self.page = Page::Close;
    }

    /// The close question as it would be drawn now, by what `close_controls` reads.
    pub(super) fn close_question(&self) -> Question {
        let tabs: Vec<&Tab> = self.closing_tabs().collect();
        let states: Vec<_> = (tabs.iter())
            .filter(|t| t.client.live())
            .filter_map(|t| t.client.client_state())
            .collect();
        Question {
            stops: (tabs.iter())
                .map(|t| {
                    let live = t.client.live();
                    let stop = t.client.stop_shown().filter(|_| live);
                    let may_run_on = if live { t.client.may_run_on() } else { &[] };
                    (t.entry.clone(), stop.cloned(), may_run_on.to_vec())
                })
                .collect(),
            keep: states.iter().any(|s| s.can_keep)
                && states.iter().all(|s| !s.has_jobs || s.can_keep),
            jobs: states.iter().any(|s| s.has_jobs),
            dirty: states.iter().any(|s| s.dirty),
            ended: tabs.iter().any(|t| t.shell.is_some() || !t.client.live()),
        }
    }

    /// Takes a press on the close question only if what it answers was drawn before it: the
    /// question drawn in this update becomes the one seen, and a press it changed is dropped,
    /// so the person sees the new list and presses again.
    pub(super) fn answers_what_was_seen(&mut self, now: Question) -> bool {
        self.closing.seen.replace(now.clone()) == Some(now)
    }

    /// The window's close button, and a quit that never closes the window.
    pub(super) fn watch_quit(&mut self, ctx: &Context) {
        let open = !self.tabs.is_empty();
        #[cfg(target_os = "macos")]
        let open = open || browser::remote::offline_changes();
        quit::publish(open);
        let quit = quit::take();
        if open && (quit.is_some() || ctx.input(|i| i.viewport().close_requested())) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.picker = None;
            self.removing = None;
            self.quit_requested(ctx, quit);
        }
        self.answer_system_quit();
    }

    /// A quit that did not come from the window's close button: Cmd+Q, the
    /// app menu or the Dock, or the system logging out. A person is asked as
    /// the close button asks. The system is never kept waiting on a person:
    /// each editor is asked to keep running where it can.
    pub(super) fn quit_requested(&mut self, ctx: &Context, quit: Option<quit::Quit>) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if quit != Some(quit::Quit::System) {
            #[cfg(target_os = "macos")]
            if self.tabs.is_empty() {
                self.closing.scope = Scope::Window;
                self.closing.saving.get_or_insert_with(Instant::now);
                return;
            }
            self.ask_close(Scope::Window);
            return;
        }
        if !self.closing.targets.is_empty() {
            self.system_quit = true;
            return;
        }
        self.closing.scope = Scope::Window;
        let states: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|t| t.client.client_state())
            .collect();
        let keep =
            states.iter().any(|s| s.can_keep) && states.iter().all(|s| !s.has_jobs || s.can_keep);
        // What a live workspace names for Stop to end, as a prompt shell with no host: a
        // program, not a terminal, and ended unkept only by a person (Codex's r4 look, 5).
        let named = (self.tabs.iter())
            .filter(|t| t.client.live())
            .filter_map(|t| t.client.stop_shown())
            .any(|(_, ends)| !ends.is_empty());
        // What can't be kept would be stopped, which no one saw: a person is asked, and the
        // system told no (Codex's third look at #107, 6).
        if !keep && (named || states.iter().any(|s| s.has_jobs)) {
            self.ask_close(Scope::Window);
            quit::reply(false);
            return;
        }
        self.system_quit = true;
        self.closing.unsure = !keep;
        self.confirm_close(ctx, true);
    }

    /// Reply to the system once the editors have answered. Silent or lost
    /// clients count as kept; only an editor refusing over unsaved files, which
    /// leaves its workspace open, holds the quit back.
    pub(super) fn answer_system_quit(&mut self) {
        if self.system_quit && self.closing.targets.is_empty() {
            self.system_quit = false;
            quit::reply(self.tabs.is_empty());
        }
    }

    /// Whether closing asks first (#107). Closing a window never stops a workspace: it asks
    /// only where this is the last window on a workspace with agents or jobs running, the
    /// other windows on it closing too, or where a shell beside a workspace would end.
    pub(super) fn close_asks(&self) -> bool {
        // A Stop let go is asked about again, whatever runs: never taken for Keep Running.
        if self.closing.refused.is_some() {
            return true;
        }
        let tabs: Vec<&Tab> = self.closing_tabs().collect();
        tabs.iter().any(|tab| {
            // A plain terminal, a shell or a command, ends with its window, as does a shell
            // beside a workspace.
            if tab.shell.is_some() || !tab.client.is_workspace() {
                return true;
            }
            // A workspace gone, or that hasn't said what runs in it, has nothing to lose here.
            let Some(state) = tab.client.client_state().filter(|_| tab.client.live()) else {
                return false;
            };
            // Desktop's own tabs on the same server, closing with this one, aren't left.
            let identity = tab.client.identity();
            let closing_with = tabs
                .iter()
                .filter(|other| identity.is_some() && other.client.identity() == identity)
                .count()
                .saturating_sub(1);
            state.has_jobs && state.others <= closing_with
        })
    }

    pub(super) fn closing_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| match self.closing.scope {
                Scope::Window => Some(t),
                Scope::Workspace => (i == self.current).then_some(t),
                Scope::Machine => (t.entry.machine_key()
                    == self.tabs[self.current].entry.machine_key())
                .then_some(t),
            })
    }

    pub(super) fn confirm_close(&mut self, ctx: &Context, keep: bool) {
        let seen = self.closing.seen.take();
        self.closing.refused = None;
        let mut tabs: Vec<_> = self.closing_tabs().collect();
        // Ask editors with unsaved changes first. A cancellation leaves
        // subsequent workspaces and ordinary terminals alone.
        tabs.sort_by_key(|t| {
            (
                t.client.live(),
                t.client.client_state().is_some_and(|s| s.dirty),
            )
        });
        // The tokens of the question the person answered; else, unasked, of what's known now.
        let shown = match seen {
            Some(seen) => (seen.stops.into_iter())
                .filter_map(|(entry, stop, _)| Some((entry, stop?.0)))
                .collect(),
            None => (tabs.iter())
                .filter_map(|t| {
                    let (token, _) = t.client.stop_shown()?;
                    Some((t.entry.clone(), token.clone()))
                })
                .collect(),
        };
        self.closing.targets = tabs.iter().map(|t| t.entry.clone()).collect();
        self.closing.shown = shown;
        self.closing.keep = keep;
        let (selected, split, divider) = (
            self.library.selected,
            self.library.split,
            self.library.divider,
        );
        self.closing.kept = (keep && self.closing.scope == Scope::Window).then(|| Kept {
            tabs: self.library.tabs.clone(),
            selected,
            split,
            divider,
        });
        self.page = Page::Session;
        #[cfg(target_os = "macos")]
        {
            self.closing.saving = Some(Instant::now());
        }
        self.advance_close(ctx);
    }

    #[cfg(all(target_os = "macos", any(test, feature = "visual")))]
    pub(super) fn save_for(&mut self, elapsed: Duration) {
        self.closing.saving = Some(Instant::now() - elapsed);
    }

    pub(super) fn saving_browser(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.closing.saving.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    // Ask all selected profiles together. The normal frame loop keeps
    // Chromium and the SSH links moving until the final writes are durable.
    #[cfg(target_os = "macos")]
    fn browser_ready(&mut self, ctx: &Context, elapsed: Duration) -> bool {
        let mut pending = false;
        for tab in &mut self.tabs {
            if self.closing.targets.iter().any(|entry| {
                tab.entry.same_target(entry)
                    && (!entry.directory.is_empty() || tab.entry.name == entry.name)
            }) {
                pending |= tab.client.draining_browser(true);
            }
        }
        let window = self.closing.scope == Scope::Window;
        let offline = window && browser::remote::offline_changes();
        if !pending && !offline {
            return true;
        }
        if pending && elapsed < Duration::from_secs(3) {
            ctx.request_repaint_after(Duration::from_millis(16));
            if elapsed >= Duration::from_millis(500) {
                saving_dialog(ctx, false);
            }
            return false;
        }
        if self.system_quit {
            return true;
        }
        if !window {
            self.closing.deferred = self
                .closing
                .targets
                .first()
                .map(|entry| self.library.machine_label(entry).to_owned());
            return true;
        }
        match saving_dialog(ctx, true) {
            Some(true) => true,
            Some(false) => {
                self.cancel_close();
                false
            }
            None => false,
        }
    }

    fn cancel_close(&mut self) {
        #[cfg(target_os = "macos")]
        for tab in &mut self.tabs {
            tab.client.draining_browser(false);
        }
        self.closing = Default::default();
    }

    fn drop_tab(&mut self, i: usize) {
        self.split = None;
        let mut tab = self.tabs.remove(i);
        // Stopped, or with nothing that keeps it, its session is gone: no row may go on offering to
        // join it.
        let entry = &tab.entry;
        let empty = self.closing.unsure && !self.closing.holding.contains(entry);
        if !self.closing.keep || empty {
            self.remote.forget_runtime(tab.client.identity());
        }
        tab.client.disconnect();
        if let Some(mut shell) = tab.shell.take() {
            shell.disconnect();
        }
        self.current = self.current.min(self.tabs.len().saturating_sub(1));
    }

    pub(super) fn advance_close(&mut self, ctx: &Context) {
        #[cfg(target_os = "macos")]
        if let Some(start) = self.closing.saving {
            if !self.browser_ready(ctx, start.elapsed()) {
                return;
            }
            self.closing.saving = None;
            if self.tabs.is_empty() {
                if self.closing.restart {
                    self.closing = Default::default();
                    self.finish_restart(ctx);
                    return;
                }
                browser::remote::shutdown();
                quit::publish(false);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        if self.closing.targets.is_empty() {
            return;
        }
        while let Some(entry) = self.closing.targets.last() {
            // The temporary guest picker and machine shell both have an
            // empty directory. Closing one must never target the other.
            let Some(i) = self.tabs.iter().position(|t| {
                t.entry.same_target(entry)
                    && (!entry.directory.is_empty() || t.entry.name == entry.name)
            }) else {
                self.cancel_close();
                return;
            };
            // A system quit never waits on a client that is silent or gone: the
            // session is hosted outside Desktop, so it counts as kept. Only an
            // explicit refusal below stops it.
            let system = self.system_quit;
            let shown = (self.closing.shown.iter())
                .find(|(shown, _)| shown == entry)
                .map(|(_, token)| token.clone());
            let limit = Duration::from_secs(if system { 3 } else { 8 });
            let tab = &mut self.tabs[i];
            if let Some(sent) = self.closing.waiting {
                let result = tab.client.client_state().map(|s| s.quit_result);
                match result {
                    Some(QuitResult::Kept | QuitResult::Stopped) => {
                        // Said with its answer, so as it was when it was kept.
                        let holds = tab.client.client_state().is_some_and(|s| s.can_keep);
                        if self.closing.unsure && holds {
                            self.closing.holding.push(entry.clone());
                        }
                    }
                    Some(QuitResult::Cancelled) => {
                        let refused = (tab.client.stop_refused())
                            .filter(|_| !system)
                            .map(String::from);
                        let scope = self.closing.scope;
                        self.cancel_close();
                        self.select(i);
                        // Let go by its server, nothing stopped: the question comes back, saying
                        // why. A plain Cancelled, as from a server before 1.34, closes it.
                        if let Some(why) = refused {
                            self.ask_close(scope);
                            self.closing.refused = Some(why);
                        }
                        return;
                    }
                    _ if !tab.client.live()
                        || (result != Some(QuitResult::Pending) && sent.elapsed() > limit) =>
                    {
                        if system {
                            self.closing.waiting = None;
                            self.closing.targets.pop();
                            self.drop_tab(i);
                            continue;
                        }
                        self.cancel_close();
                        self.select(i);
                        self.error = "No close confirmation from Cellix. Check the workspace before retrying.".into();
                        return;
                    }
                    _ => {
                        ctx.request_repaint_after(Duration::from_millis(100));
                        return;
                    }
                }
            } else if tab.client.live() {
                tab.in_shell = false;
                tab.shell_focus = false;
                self.select(i);
                if self.tabs[i]
                    .client
                    .request_quit(self.closing.keep, shown.as_deref())
                {
                    self.closing.waiting = Some(Instant::now());
                    ctx.request_repaint();
                } else if system {
                    self.closing.targets.pop();
                    self.drop_tab(i);
                    continue;
                } else {
                    self.cancel_close();
                    self.error =
                        "Cellix is not ready to close. Check the connection and client version."
                            .into();
                }
                return;
            }
            self.closing.waiting = None;
            self.closing.targets.pop();
            self.drop_tab(i);
        }
        #[cfg(target_os = "macos")]
        let deferred = self.closing.deferred.take();
        let restart = self.closing.restart;
        let window = self.closing.scope == Scope::Window;
        let mut kept = self.closing.kept.take().filter(|_| self.tabs.is_empty());
        if self.closing.unsure {
            let holding = std::mem::take(&mut self.closing.holding);
            kept = kept.and_then(|kept| kept.only(&holding));
        }
        self.closing = Default::default();
        if let Some(kept) = kept {
            // The sessions are still running. Leave their workspaces saved,
            // with the tokens that reattach them, and open them at launch.
            self.library.tabs = kept.tabs.clone();
            self.library.selected = kept.selected;
            self.library.split = kept.split;
            self.library.divider = kept.divider;
            self.library.kept = !kept.tabs.is_empty();
            self.previous = kept.tabs;
        }
        if self.tabs.is_empty() {
            self.focus = false;
            self.back();
            if restart {
                self.finish_restart(ctx);
            } else if window {
                #[cfg(target_os = "macos")]
                browser::remote::shutdown();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else {
            self.select(self.current);
        }
        #[cfg(target_os = "macos")]
        if let Some(machine) = deferred {
            self.error =
                format!("Browser data is in memory. Desktop will retry when {machine} reconnects.");
        }
    }
}

#[cfg(target_os = "macos")]
fn saving_dialog(ctx: &Context, failed: bool) -> Option<bool> {
    let id = egui::Id::unique("save-browser");
    let modal = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).fade_in(!cfg!(feature = "visual")))
        .frame(egui::Frame::popup(&ctx.global_style()).corner_radius(14).inner_margin(22))
        .backdrop_color(Color32::from_black_alpha(110))
        .show(ctx, |ui| {
            if !failed {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Saving browser data…");
                });
                return None;
            }
            ui.set_width((ctx.content_rect().width() - 76.).clamp(200.,420.));
            ui.spacing_mut().interact_size.y = 32.;
            ui.spacing_mut().item_spacing = egui::vec2(9., 10.);
            ui.heading("Browser data hasn’t been saved");
            ui.label("Stay open to finish saving or retry on reconnect. Quitting now loses unsaved changes.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Stay open").clicked() {
                    Some(false)
                } else if ui.button("Quit without saving").clicked() {
                    Some(true)
                } else {
                    None
                }
            }).inner
        });
    if failed && modal.should_close() {
        Some(false)
    } else {
        modal.inner
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn check_browser_close() {
    use crate::tests::frame;
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let mut client = Terminal::offline_view(Profile::Shell {
        executable: "/bin/sh".into(),
        directory: dir.path().to_owned(),
    });
    let machine = "test-offline-remote";
    client
        .visual_view()
        .unwrap()
        .browser
        .pending_save_fixture(machine);
    app.tabs.push(Tab {
        entry: Bookmark {
            kind: Kind::Ssh,
            host: machine.into(),
            name: "Orchard".into(),
            directory: "/one".into(),
            ..Default::default()
        },
        client,
        shell: None,
        in_shell: false,
        shell_focus: false,
        disconnected: false,
    });
    app.select(0);
    app.ask_close(Scope::Workspace);
    app.confirm_close(&ctx, true);
    assert_eq!(app.tabs.len(), 1);
    assert!(!frame(&mut app, &ctx, None).contains("Saving browser data"));
    app.save_for(Duration::from_millis(550));
    frame(&mut app, &ctx, None);
    assert!(frame(&mut app, &ctx, None).contains("Saving browser data…"));
    assert_eq!(app.tabs.len(), 1);
    app.save_for(Duration::from_secs(3));
    frame(&mut app, &ctx, None);
    assert!(app.tabs.is_empty());
    assert!(
        app.error
            .contains("retry when test-offline-remote reconnects"),
        "{}",
        app.error
    );
    assert!(browser::remote::offline_changes());
    // Cmd+Q from Home must still give a person the chance to reconnect.
    app.quit_requested(&ctx, Some(quit::Quit::Person));
    frame(&mut app, &ctx, None);
    let warning = frame(&mut app, &ctx, None);
    assert!(
        warning.contains("Quit without saving") && warning.contains("Stay open"),
        "{warning}"
    );
    frame(&mut app, &ctx, Some((Modifiers::NONE, Key::Escape)));
    assert!(!app.saving_browser());
    assert!(browser::remote::offline_changes());
    app.restart_now(&ctx);
    assert!(!app.restarting_allowed());
    assert!(frame(&mut app, &ctx, None).contains("Quit without saving"));
    app.cancel_close();
    assert!(browser::remote::offline_changes());
    browser::remote::shutdown();
}

#[test]
#[cfg(unix)]
fn machine_confirmation_leaves_other_hosts_open() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    for (host, name) in [("alpha", "app"), ("beta", "app"), ("alpha", "docs")] {
        app.tabs.push(Tab {
            entry: Bookmark {
                kind: Kind::Ssh,
                host: host.into(),
                name: name.into(),
                directory: format!("/{name}"),
                ..Default::default()
            },
            client: Terminal::new(
                Profile::Shell {
                    executable: "/bin/sh".into(),
                    directory: dir.path().to_owned(),
                },
                None,
            ),
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    app.select(2);
    app.ask_close(Scope::Machine);
    assert_eq!(app.closing_tabs().count(), 2);
    app.confirm_close(&ctx, false);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[app.current].entry.host, "beta");
    app.ask_close(Scope::Window);
    app.confirm_close(&ctx, false);
    assert!(app.tabs.is_empty() && app.page == Page::Home);
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn desktop_waits_for_real_editors_before_closing_a_machine() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let _served = crate::tests::Served::new(
        &crate::tests::repo_cli(),
        &[&root.join("notes"), &root.join("code")],
    );
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    for name in ["notes", "code"] {
        let directory = dir.path().canonicalize().unwrap().join(name);
        std::fs::create_dir(&directory).unwrap();
        app.tabs.push(Tab {
            entry: Bookmark {
                name: name.into(),
                directory: directory.display().to_string(),
                ..Default::default()
            },
            client: Terminal::new(
                Profile::Local {
                    executable: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("../target/debug/cellix")
                        .canonicalize()
                        .unwrap(),
                    directory,
                    theme: "auto".into(),
                },
                None,
            ),
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    app.select(0);
    let pump = |app: &mut Desktop| {
        for t in &mut app.tabs {
            t.tick(&ctx);
        }
        app.advance_close(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    };
    // Waited for as Desktop waits for a workspace it opens: until each is live with its
    // state, or says it couldn't connect, up to Desktop's own minute. Beside every other
    // test in a verify the editors took past the 5 s this once had.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app
        .tabs
        .iter()
        .all(|t| t.client.live() && t.client.client_state().is_some())
    {
        pump(&mut app);
        for t in &app.tabs {
            let state = t.client.connection_state();
            assert!(
                state.couldnt_connect().is_none(),
                "{} couldn't connect: {state:?} {}",
                t.entry.name,
                t.client.diagnostics()
            );
        }
        assert!(Instant::now() < deadline, "editor handshake timed out");
    }
    app.ask_close(Scope::Machine);
    app.confirm_close(&ctx, false);
    assert_eq!(app.tabs.len(), 2);
    for _ in 0..250 {
        pump(&mut app);
        if app.tabs.is_empty() {
            break;
        }
    }
    assert!(
        app.tabs.is_empty(),
        "{} {:?}",
        app.error,
        app.tabs
            .iter()
            .map(|t| t.client.client_state())
            .collect::<Vec<_>>()
    );
}

impl Desktop {
    pub(super) fn dismiss_finished_shells(&mut self) {
        // Stay out of the way of a modal or a pending batch of editor prompts.
        if self.page != Page::Session || !self.closing.targets.is_empty() {
            return;
        }
        for i in (0..self.tabs.len()).rev() {
            if !standalone(&self.tabs[i].entry) || !self.tabs[i].client.exited_cleanly {
                continue;
            }
            self.tabs.remove(i);
            self.split = None;
            if self.tabs.is_empty() {
                self.current = 0;
                self.focus = false;
                self.back();
                return;
            }
            if self.current >= i {
                self.current = self.current.saturating_sub(1);
            }
            self.select(self.current);
        }
    }
}

#[test]
#[cfg(unix)]
fn exit_from_a_separate_shell_returns_to_the_remaining_tab_or_home() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    for name in ["first", "second"] {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        app.tabs.push(Tab {
            entry: Bookmark {
                kind: Kind::Shell,
                name: name.into(),
                directory: path.display().to_string(),
                ..Default::default()
            },
            client: Terminal::new(
                Profile::Shell {
                    executable: "/bin/sh".into(),
                    directory: path,
                },
                None,
            ),
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    app.select(1);
    app.split = Some([0, 1]);
    for remaining in [1, 0] {
        app.tabs[app.current].client.send(b"exit 0\r".to_vec());
        for _ in 0..200 {
            app.tabs[app.current].tick(&ctx);
            app.dismiss_finished_shells();
            if app.tabs.len() == remaining {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(app.tabs.len(), remaining);
        assert!(app.split.is_none());
        assert_eq!(app.current, 0);
    }
    assert!(app.page == Page::Home);
}

#[cfg(all(test, unix))]
fn shell_tab(dir: &std::path::Path, name: &str) -> Tab {
    Tab {
        entry: Bookmark {
            kind: Kind::Shell,
            name: name.into(),
            directory: dir.display().to_string(),
            ..Default::default()
        },
        client: Terminal::new(
            Profile::Shell {
                executable: "/bin/sh".into(),
                directory: dir.to_owned(),
            },
            None,
        ),
        shell: None,
        in_shell: false,
        shell_focus: false,
        disconnected: false,
    }
}

/// Closing a window lets its workspaces go on, asking nothing, unless it's the last window on
/// a workspace with agents or jobs running; a plain terminal ends with it, so it asks (#107).
#[test]
#[cfg(unix)]
fn closing_asks_only_where_something_would_end() {
    use cellix_wire::{ClientKind, Elsewhere, QuitState, Summary};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = |has_jobs: bool, others: usize| Summary {
        quit: QuitState {
            can_keep: true,
            has_jobs,
            ..QuitState::default()
        },
        others: (0..others)
            .map(|n| Elsewhere {
                view: n as u32 + 2,
                kind: ClientKind::Terminal,
                machine: Some("dev-box".into()),
            })
            .collect(),
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    workspace.client.pretend_workspace(&summary(false, 0));
    app.tabs.push(workspace);
    app.select(0);
    app.closing.scope = Scope::Window;
    assert!(!app.close_asks(), "nothing runs: it goes on, unasked");
    app.tabs[0].client.pretend_workspace(&summary(true, 0));
    assert!(
        app.close_asks(),
        "the last window on a workspace with an agent running"
    );
    app.tabs[0].client.pretend_workspace(&summary(true, 1));
    assert!(!app.close_asks(), "another window still has it");
    app.tabs[0] = shell_tab(dir.path(), "docs");
    assert!(app.close_asks(), "a shell ends with its window");
}

// Cmd+Q, the app menu and the Dock reach Desktop only as `quit::request`, made
// by the delegate's applicationShouldTerminate:. Nothing else shows the dialog.
#[test]
#[cfg(unix)]
fn a_quit_that_never_closes_the_window_still_asks_stop_or_keep() {
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    // Nothing open: the quit goes ahead.
    app.watch_quit(&ctx);
    assert!(!quit::request(false));
    app.tabs.push(shell_tab(dir.path(), "docs"));
    app.select(0);
    app.watch_quit(&ctx);
    assert!(quit::request(false), "the delegate must hold the quit back");
    app.watch_quit(&ctx);
    assert!(app.page == Page::Close && app.closing.scope == Scope::Window);
    assert_eq!(app.tabs.len(), 1, "asking closes nothing");
    crate::tests::frame(&mut app, &ctx, None);
    let text = crate::tests::frame(&mut app, &ctx, None);
    assert!(text.contains("Quit Cellix Desktop?"), "{text}");
    assert!(text.contains("Cancel"), "{text}");
    // Cancel leaves the workspace as it was.
    app.back();
    assert_eq!(app.tabs.len(), 1);
}

#[test]
#[cfg(unix)]
fn a_system_quit_is_answered_without_waiting_for_a_person() {
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.tabs.push(shell_tab(dir.path(), "docs"));
    app.select(0);
    app.watch_quit(&ctx);
    assert!(quit::request(true));
    app.watch_quit(&ctx);
    assert!(app.page != Page::Close, "logout must not wait on a dialog");
    assert!(app.tabs.is_empty() && !app.system_quit);
}

/// Stop and Quit names what it ends, every program by name, and a Stop chosen from it
/// carries the token of what it named, which the workspace checks. A quit from the system
/// never stops what can't be kept: it asks, as a person's quit does (Codex's third look at
/// #107, 6).
#[test]
#[cfg(unix)]
fn desktop_stops_only_what_its_question_named() {
    use cellix_wire::{QuitState, Summary};
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = Summary {
        quit: QuitState {
            can_keep: false,
            has_jobs: true,
            ends: vec!["claude-1".into(), "npm run watch:integration-tests".into()],
            stop: Some("t1".into()),
            ..QuitState::default()
        },
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    workspace.client.pretend_workspace(&summary);
    app.tabs.push(workspace);
    app.select(0);
    assert_eq!(
        app.tabs[0]
            .client
            .stop_shown()
            .map(|(token, _)| token.as_str()),
        Some("t1")
    );
    app.ask_close(Scope::Window);
    crate::tests::frame(&mut app, &ctx, None);
    let text = crate::tests::frame(&mut app, &ctx, None);
    assert!(
        text.contains("claude-1") && text.contains("npm run watch:integration-tests"),
        "{text}"
    );
    app.back();

    // The system's quit, with a job that can't be kept: asked, never stopped unseen.
    app.watch_quit(&ctx);
    assert!(quit::request(true));
    app.watch_quit(&ctx);
    assert!(app.page == Page::Close, "asked, not stopped");
    assert_eq!(app.tabs.len(), 1);
    app.back();
}

/// The last window on a workspace where only a notebook's cells run asks before it closes, and
/// names them. It offers Keep Running just where the workspace's server can keep them, and the
/// system's quit never stops what it can't (#322).
#[test]
#[cfg(unix)]
fn the_last_window_asks_about_a_notebooks_cells() {
    use cellix_wire::{QuitState, Summary};
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for can_keep in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
        // As the workspace's own summary says it, with no session beside the notebook.
        let summary = Summary {
            quit: QuitState {
                can_keep,
                has_jobs: true,
                ends: vec!["cells in analysis.ipynb".into()],
                stop: Some("t1".into()),
                ..QuitState::default()
            },
            ..Summary::default()
        };
        let mut workspace = shell_tab(dir.path(), "orchard");
        workspace.entry.kind = Kind::Local;
        workspace.client.pretend_workspace(&summary);
        app.tabs.push(workspace);
        app.select(0);
        app.ask_close(Scope::Window);
        assert!(app.close_asks());
        crate::tests::frame(&mut app, &ctx, None);
        let text = crate::tests::frame(&mut app, &ctx, None);
        assert!(app.page == Page::Close, "asked, not closed");
        assert_eq!(app.tabs.len(), 1);
        for words in [
            "Quit Cellix Desktop?",
            "cells in analysis.ipynb",
            "Stop and Quit",
        ] {
            assert!(text.contains(words), "{words}: {text}");
        }
        assert_eq!(text.contains("Keep Running"), can_keep, "{text}");
        app.back();
        if !can_keep {
            app.watch_quit(&ctx);
            assert!(quit::request(true));
            app.watch_quit(&ctx);
            assert!(app.page == Page::Close, "asked, not stopped");
            app.back();
        }
    }
}

/// The question never promises the end of an agent a Stop may not reach: it's named apart, with
/// why (codex-review on #347's gate, 8).
#[test]
#[cfg(unix)]
fn the_close_question_names_apart_what_may_run_on() {
    use cellix_wire::{MayRunOn, QuitState, Summary};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = |may_run_on: Vec<MayRunOn>| Summary {
        quit: QuitState {
            can_keep: true,
            has_jobs: true,
            ends: vec!["claude-1".into(), "lead".into()],
            may_run_on,
            stop: Some("t1".into()),
            ..QuitState::default()
        },
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    workspace.client.pretend_workspace(&summary(vec![MayRunOn {
        name: "lead".into(),
        starting: false,
    }]));
    app.tabs.push(workspace);
    app.select(0);
    app.ask_close(Scope::Window);
    crate::tests::frame(&mut app, &ctx, None);
    let text = crate::tests::frame(&mut app, &ctx, None);
    let at = |words: &str| {
        text.find(words)
            .unwrap_or_else(|| panic!("{words}: {text}"))
    };
    let (ends, may) = (at("Stop and Quit ends"), at("May run on after that"));
    assert!(ends < at("claude-1") && at("claude-1") < may, "{text}");
    assert!(may < at("lead   ·   not answering"), "{text}");
    assert!(!text.contains("ends them."), "it promises them all: {text}");

    // With its tab there, it's one that ends.
    app.tabs[0].client.pretend_workspace(&summary(Vec::new()));
    let text = crate::tests::frame(&mut app, &ctx, None);
    assert!(!text.contains("May run on"), "{text}");

    // One workspace's lead is reached as another's is lost: not the question that was shown.
    let silent = || {
        vec![MayRunOn {
            name: "lead".into(),
            starting: false,
        }]
    };
    let mut second = shell_tab(dir.path(), "notes");
    second.entry.kind = Kind::Local;
    second.client.pretend_workspace(&summary(Vec::new()));
    app.tabs.push(second);
    app.tabs[0].client.pretend_workspace(&summary(silent()));
    let shown = app.close_question();
    app.answers_what_was_seen(shown.clone());
    assert!(app.answers_what_was_seen(shown));
    app.tabs[0].client.pretend_workspace(&summary(Vec::new()));
    app.tabs[1].client.pretend_workspace(&summary(silent()));
    let now = app.close_question();
    assert!(
        !app.answers_what_was_seen(now),
        "a press for the first's lead covers the second's"
    );
}

/// Closing a workspace whose one agent doesn't answer promises no end, whether it can be kept or
/// not (codex-review on #347's gate).
#[test]
#[cfg(unix)]
fn closing_a_workspace_never_promises_the_end_of_a_silent_agent() {
    use cellix_wire::{MayRunOn, QuitState, Summary};
    for can_keep in [true, false] {
        for (ends, words) in [
            (vec!["lead"], "may not reach what runs"),
            (vec!["claude-1", "lead"], "ends those that answer"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let ctx = Context::default();
            let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
            let mut workspace = shell_tab(dir.path(), "orchard");
            workspace.entry.kind = Kind::Local;
            workspace.client.pretend_workspace(&Summary {
                quit: QuitState {
                    can_keep,
                    has_jobs: true,
                    ends: ends.into_iter().map(String::from).collect(),
                    may_run_on: vec![MayRunOn {
                        name: "lead".into(),
                        starting: true,
                    }],
                    stop: Some("t1".into()),
                    ..QuitState::default()
                },
                ..Summary::default()
            });
            app.tabs.push(workspace);
            app.select(0);
            app.ask_close(Scope::Workspace);
            crate::tests::frame(&mut app, &ctx, None);
            let text = crate::tests::frame(&mut app, &ctx, None);
            assert!(text.contains(words), "{can_keep}: {text}");
            assert!(!text.contains("ends running jobs"), "{can_keep}: {text}");
            assert!(text.contains("still starting"), "{can_keep}: {text}");
        }
    }
}

/// Closing a workspace, or a machine's, names what its Stop ends as quitting does, each
/// agent and job by name under its workspace, and says where nothing runs (#151).
#[test]
#[cfg(unix)]
fn closing_a_workspace_or_a_machine_names_what_runs() {
    use cellix_wire::{QuitState, Summary};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    for (name, ends) in [
        (
            "orchard",
            vec!["claude-1", "npm run watch:integration-tests"],
        ),
        ("meadow", vec![]),
    ] {
        let summary = Summary {
            quit: QuitState {
                has_jobs: !ends.is_empty(),
                ends: ends.into_iter().map(String::from).collect(),
                stop: Some(format!("t-{name}")),
                ..QuitState::default()
            },
            ..Summary::default()
        };
        let mut workspace = shell_tab(dir.path(), name);
        workspace.entry.kind = Kind::Local;
        workspace.client.pretend_workspace(&summary);
        app.tabs.push(workspace);
    }
    app.select(0);
    let asked = |app: &mut Desktop, scope| {
        app.ask_close(scope);
        crate::tests::frame(app, &ctx, None);
        let text = crate::tests::frame(app, &ctx, None);
        app.back();
        // The dialog alone, from its title: the sidebar beside it lists every workspace.
        let start = (text.find("Close workspace?"))
            .or_else(|| text.find("Close machine workspaces?"))
            .unwrap_or_else(|| panic!("no close question: {text}"));
        text[start..].to_string()
    };

    let workspace = asked(&mut app, Scope::Workspace);
    assert!(workspace.contains("Close workspace?"), "{workspace}");
    assert!(
        workspace.contains("Stop and Close ends")
            && workspace.contains("claude-1")
            && workspace.contains("npm run watch:integration-tests"),
        "{workspace}"
    );
    assert!(!workspace.contains("meadow"), "only its own: {workspace}");

    let machine = asked(&mut app, Scope::Machine);
    assert!(machine.contains("Close machine workspaces?"), "{machine}");
    assert!(
        machine.contains("claude-1") && machine.contains("npm run watch:integration-tests"),
        "{machine}"
    );
    assert!(
        machine.contains("nothing running"),
        "the other said: {machine}"
    );
}

/// The system's quit never stops what a workspace named without keeping it: a prompt shell
/// with no host, no job running and nothing to keep it, is listed by Stop, so the quit asks a
/// person and tells the system no. A workspace with nothing named, as a plain terminal, ends
/// without a dialog, as logout needs (Codex's r4 look at #107, 5).
#[test]
#[cfg(unix)]
fn a_system_quit_asks_before_stopping_an_unhosted_shell_it_named() {
    use cellix_wire::{QuitState, Summary};
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = |ends: Vec<String>| Summary {
        quit: QuitState {
            can_keep: false,
            has_jobs: false,
            ends,
            stop: Some("t1".into()),
            ..QuitState::default()
        },
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    workspace
        .client
        .pretend_workspace(&summary(vec!["Shell".into()]));
    app.tabs.push(workspace);
    app.select(0);
    app.watch_quit(&ctx);
    assert!(quit::request(true));
    app.watch_quit(&ctx);
    assert!(app.page == Page::Close, "asked, not stopped unseen");
    assert_eq!(app.tabs.len(), 1);
    assert!(!app.system_quit, "the system was told no");
    app.back();

    // Nothing named: the workspace ends as a plain terminal does, unasked.
    app.tabs[0].client.pretend_workspace(&summary(Vec::new()));
    app.watch_quit(&ctx);
    assert!(quit::request(true));
    app.watch_quit(&ctx);
    assert!(app.page != Page::Close, "logout never waits on a dialog");
}

/// A Stop its workspace's server let go, nothing stopped, brings the close question back
/// saying why, and it's asked whatever runs, never taken for Keep Running. A plain Cancelled,
/// as from a server before 1.34, which says no why, just closes the question as before
/// (claude-5 on #107's merge).
#[test]
#[cfg(unix)]
fn a_stop_its_server_let_go_asks_again_saying_why() {
    use cellix_wire::{QuitResult as Wire, QuitState, Summary};
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = |result: Wire, refused: Option<&str>| Summary {
        quit: QuitState {
            can_keep: true,
            has_jobs: false,
            stop: Some("t1".into()),
            result,
            refused: refused.map(String::from),
            ..QuitState::default()
        },
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    app.tabs.push(workspace);
    app.select(0);
    let why = "What Stop would end changed since it was shown: nothing was stopped";
    for refused in [Some(why), None] {
        app.tabs[0]
            .client
            .pretend_workspace(&summary(Wire::Idle, None));
        app.ask_close(Scope::Workspace);
        app.confirm_close(&ctx, false);
        for _ in 0..50 {
            app.advance_close(&ctx);
            if app.tabs[0].client.quit_asked().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            app.tabs[0].client.quit_asked(),
            Some(&(false, Some("t1".to_string()))),
            "{refused:?}: Stop asked"
        );
        app.tabs[0]
            .client
            .pretend_workspace(&summary(Wire::Cancelled, refused));
        app.advance_close(&ctx);
        assert_eq!(app.tabs.len(), 1, "nothing closed");
        match refused {
            Some(why) => {
                assert!(app.page == Page::Close, "asked again");
                assert!(app.close_asks(), "asked, never taken for Keep Running");
                // A modal is laid out in its first frame and drawn from the next.
                crate::tests::frame(&mut app, &ctx, None);
                let text = crate::tests::frame(&mut app, &ctx, None);
                assert!(text.contains(why), "{text}");
                app.back();
            }
            None => assert!(
                app.page != Page::Close,
                "a plain Cancelled closes the question"
            ),
        }
    }
}

/// A Stop answers the list the person saw. A press whose release lands in the update that
/// brought a different list, of the same height, isn't taken for the new one: that list is
/// drawn, and only a press on it stops it, by its own token (Codex's fourth look at #107, 4).
#[test]
#[cfg(unix)]
fn a_press_answers_only_the_list_already_drawn() {
    use cellix_wire::{QuitState, Summary};
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, Shape, pos2, vec2};
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = |token: &str, ends: &str| Summary {
        quit: QuitState {
            can_keep: false,
            has_jobs: true,
            ends: vec![ends.into()],
            stop: Some(token.into()),
            ..QuitState::default()
        },
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    workspace
        .client
        .pretend_workspace(&summary("t1", "claude-1"));
    app.tabs.push(workspace);
    app.select(0);
    let frame = |app: &mut Desktop, events: Vec<Event>| -> Vec<(String, Pos2)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
        (output.shapes.into_iter())
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect()
    };
    let press = |at: Pos2, pressed: bool| {
        vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    let says = |texts: &[(String, Pos2)], words: &str| texts.iter().any(|(t, _)| t == words);
    app.ask_close(Scope::Window);
    frame(&mut app, Vec::new());
    let texts = frame(&mut app, Vec::new());
    assert!(says(&texts, "claude-1"), "{texts:?}");
    let (_, stop) = (texts.iter())
        .find(|(t, _)| t == "Stop and Quit")
        .cloned()
        .expect("the question offers Stop and Quit");
    frame(&mut app, press(stop, true));
    // Another list comes in the update that takes the release.
    app.tabs[0]
        .client
        .pretend_workspace(&summary("t2", "codex-2"));
    let texts = frame(&mut app, press(stop, false));
    assert!(says(&texts, "codex-2"), "the new list is drawn: {texts:?}");
    frame(&mut app, Vec::new());
    assert_eq!(
        app.tabs[0].client.quit_asked(),
        None,
        "a press made on claude-1's list never stops codex-2's"
    );
    assert!(app.page == Page::Close, "still asking");

    // Pressed on the list now drawn, it stops that, by its token.
    frame(&mut app, press(stop, true));
    frame(&mut app, press(stop, false));
    frame(&mut app, Vec::new());
    assert_eq!(
        app.tabs[0].client.quit_asked(),
        Some(&(false, Some("t2".to_string())))
    );
}

// Keep Running through a quit of the whole window, then a new Desktop opens the
// same workspace attached to the session that kept running.
#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn keep_running_leaves_the_session_and_a_new_desktop_reattaches_to_it() {
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("desktop.json");
    let project = dir.path().canonicalize().unwrap().join("orchard");
    std::fs::create_dir(&project).unwrap();
    let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&project]);
    let entry = Bookmark {
        name: "orchard".into(),
        space: "Personal".into(),
        directory: project.display().to_string(),
        ..Default::default()
    };
    let executable = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    // Restoring opens a local profile too. Use the same CLI on both launches
    // even when an older Cellix is installed on PATH.
    TEST_CLI.with(|cli| *cli.borrow_mut() = Some(executable));
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    app.open(entry, None);
    let pump = |app: &mut Desktop| {
        for t in &mut app.tabs {
            t.tick(&ctx);
        }
        app.advance_close(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    };
    for _ in 0..400 {
        pump(&mut app);
        if app.tabs[0].client.live()
            && app.tabs[0].client.client_state().is_some()
            && app.tabs[0].client.identity().is_some()
        {
            break;
        }
    }
    let identity = app.tabs[0].client.identity().expect("a session").to_owned();
    app.save_changes();
    // The person chooses Keep Running in the dialog.
    quit::publish(true);
    assert!(quit::request(false));
    app.watch_quit(&ctx);
    assert!(app.page == Page::Close);
    app.confirm_close(&ctx, true);
    for _ in 0..400 {
        pump(&mut app);
        if app.tabs.is_empty() {
            break;
        }
    }
    assert!(app.tabs.is_empty(), "{}", app.error);
    // What the next draw does at the end of that frame.
    app.save_changes();
    drop(app);
    let saved = Library::load(&path).unwrap();
    assert!(saved.kept && saved.tabs.len() == 1 && saved.tabs[0].1.as_deref() == Some(&identity));
    let mut next = Desktop::load(path.clone(), &ctx).unwrap();
    assert_eq!(next.tabs.len(), 1, "the workspace reopens by itself");
    for _ in 0..400 {
        for t in &mut next.tabs {
            t.tick(&ctx);
        }
        if next.tabs[0].client.live() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let client = &next.tabs[0].client;
    assert!(client.live(), "{}", client.diagnostics());
    assert_eq!(client.identity(), Some(identity.as_str()), "same session");
    assert_eq!(client.connection_state(), recovery::State::Restored);
    // Reopened once: a later launch starts as the person left it.
    next.save_changes();
    assert!(!Library::load(&path).unwrap().kept);
    // A Stop quit leaves nothing to restore.
    next.ask_close(Scope::Window);
    next.confirm_close(&ctx, false);
    for _ in 0..400 {
        for t in &mut next.tabs {
            t.tick(&ctx);
        }
        next.advance_close(&ctx);
        if next.tabs.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    next.save_changes();
    let stopped = Library::load(&path).unwrap();
    assert!(!stopped.kept && stopped.tabs.is_empty());
}

// The person's adpilot in 0.37.0, with the real CLI: nothing ran in the workspace,
// so Keep Running left nothing for its broker to keep, and the broker stopped
// two seconds after Desktop let go. The next Desktop opens the folder again by
// itself; it used to stop at "Original session ended" and Reopen folder.
#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn keep_running_with_nothing_running_reopens_the_folder_at_the_next_launch() {
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("desktop.json");
    let project = dir.path().canonicalize().unwrap().join("adpilot");
    std::fs::create_dir(&project).unwrap();
    let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&project]);
    let entry = Bookmark {
        name: "adpilot".into(),
        space: "Personal".into(),
        directory: project.display().to_string(),
        ..Default::default()
    };
    let executable = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    TEST_CLI.with(|cli| *cli.borrow_mut() = Some(executable.clone()));
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    app.open(entry, None);
    let pump = |app: &mut Desktop| {
        for t in &mut app.tabs {
            t.tick(&ctx);
        }
        app.reopen_ended();
        app.advance_close(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    };
    for _ in 0..400 {
        pump(&mut app);
        if app.tabs[0].client.live() && app.tabs[0].client.client_state().is_some() {
            break;
        }
    }
    let first = app.tabs[0].client.identity().expect("a session").to_owned();
    app.save_changes();
    quit::publish(true);
    assert!(quit::request(false));
    app.watch_quit(&ctx);
    app.confirm_close(&ctx, true);
    for _ in 0..400 {
        pump(&mut app);
        if app.tabs.is_empty() {
            break;
        }
    }
    assert!(app.tabs.is_empty(), "{}", app.error);
    app.save_changes();
    drop(app);
    assert!(Library::load(&path).unwrap().kept);
    // Its broker had nothing to keep: it stops once idle, before the next launch.
    std::thread::sleep(Duration::from_secs(4));

    let mut next = Desktop::load(path.clone(), &ctx).unwrap();
    assert_eq!(next.tabs.len(), 1, "the workspace reopens by itself");
    let started = Instant::now();
    while !next.tabs[0].client.live() {
        pump(&mut next);
        let state = next.tabs[0].client.connection_state();
        assert!(
            !next.tabs[0].client.can_reopen_folder(),
            "left asking to Reopen folder: {state:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{}",
            next.tabs[0].client.diagnostics()
        );
    }
    assert_eq!(next.tabs.len(), 1);
    assert_ne!(next.tabs[0].client.identity(), Some(first.as_str()));
    assert_eq!(
        next.tabs[0].client.connection_state(),
        recovery::State::Connected
    );
    next.tabs[0].client.disconnect();
}

/// A logout asks a workspace nothing is known to run in to keep, never to stop: it may have
/// started an agent this moment. Only one that then says it holds something opens again (#347).
#[test]
#[cfg(unix)]
fn a_logout_keeps_an_agent_desktop_has_not_heard_of() {
    use cellix_wire::{QuitResult as Said, QuitState, Summary};
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for holds in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
        let mut tab = shell_tab(dir.path(), "orchard");
        tab.entry.kind = Kind::Local;
        tab.client = Terminal::silent_client(
            r#"{"can_keep":false,"has_jobs":false,"dirty":false,"quit_result":"idle"}"#,
        );
        app.library.tabs = vec![(tab.entry.clone(), None)];
        app.tabs.push(tab);
        app.select(0);
        app.watch_quit(&ctx);
        assert!(quit::request(true));
        app.watch_quit(&ctx);
        assert!(app.page != Page::Close, "logout never waits on a dialog");
        let asked = app.tabs[0].client.quit_asked().expect("it's asked");
        assert!(asked.0, "asked to stop what nobody had heard of");
        app.tabs[0].client.pretend_workspace(&Summary {
            quit: QuitState {
                can_keep: holds,
                has_jobs: holds,
                result: Said::Kept,
                ..QuitState::default()
            },
            ..Summary::default()
        });
        app.advance_close(&ctx);
        assert!(app.tabs.is_empty() && app.error.is_empty(), "{}", app.error);
        assert_eq!(app.library.kept, holds, "only what holds something returns");
        app.watch_quit(&ctx);
        assert!(!app.system_quit, "the system got its answer");
    }
}

// A hung client must not stop the Mac logging out. Its session lives outside
// Desktop, so after the bounded wait it counts as kept and the quit goes on.
#[test]
#[cfg(unix)]
fn a_silent_client_does_not_hold_up_a_system_quit() {
    let _serial = quit::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let mut tab = shell_tab(dir.path(), "orchard");
    tab.client = Terminal::silent_client(
        r#"{"can_keep":true,"has_jobs":true,"dirty":false,"quit_result":"idle"}"#,
    );
    app.tabs.push(tab);
    app.select(0);
    app.watch_quit(&ctx);
    assert!(quit::request(true));
    app.watch_quit(&ctx);
    assert!(
        app.closing.waiting.is_some(),
        "the editor was asked to keep"
    );
    assert_eq!(app.tabs.len(), 1, "not dropped before the wait is over");
    app.advance_close(&ctx);
    assert_eq!(app.tabs.len(), 1);
    app.closing.waiting = Some(Instant::now() - Duration::from_secs(60));
    app.advance_close(&ctx);
    assert!(app.tabs.is_empty() && app.error.is_empty(), "{}", app.error);
    app.watch_quit(&ctx);
    assert!(!app.system_quit, "the system got its answer");
}

/// The sidebar's foot says memory is short while a workspace's server says so (#381).
#[test]
#[cfg(unix)]
fn desktop_says_at_the_sidebars_foot_that_memory_is_short() {
    use cellix_wire::{MemoryShort, Summary};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let summary = |memory_short| Summary {
        memory_short,
        ..Summary::default()
    };
    let mut workspace = shell_tab(dir.path(), "orchard");
    workspace.entry.kind = Kind::Local;
    workspace.client.pretend_workspace(&summary(None));
    app.tabs.push(workspace);
    app.select(0);
    let says = |app: &mut Desktop, ctx: &Context| {
        crate::tests::painted(app, ctx, vec![]);
        crate::tests::painted(app, ctx, vec![])
            .iter()
            .any(|(words, _)| words.starts_with("Memory short"))
    };
    assert!(!says(&mut app, &ctx));
    let short = Some(MemoryShort {
        free: Some(4 << 30),
    });
    app.tabs[0].client.pretend_workspace(&summary(short));
    assert!(says(&mut app, &ctx));
    // Pressed, it opens the page that shows what holds it.
    let words = crate::tests::painted(&mut app, &ctx, vec![]);
    let (_, at) = (words.iter())
        .find(|(words, _)| words.starts_with("Memory short"))
        .unwrap();
    let pos = *at + egui::vec2(4., 4.);
    for pressed in [true, false] {
        let button = egui::PointerButton::Primary;
        let modifiers = Default::default();
        let press = egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        };
        crate::tests::painted(&mut app, &ctx, vec![egui::Event::PointerMoved(pos), press]);
    }
    assert!(app.page == Page::Machine);
}
