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
    waiting: Option<Instant>,
}

impl Desktop {
    pub(super) fn ask_close(&mut self, scope: Scope) {
        if self.tabs.is_empty() || !self.closing.targets.is_empty() {
            return;
        }
        self.closing.scope = scope;
        self.page = Page::Close;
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
        let mut tabs: Vec<_> = self.closing_tabs().collect();
        // Ask editors with unsaved changes first. A cancellation leaves
        // subsequent workspaces and ordinary terminals alone.
        tabs.sort_by_key(|t| {
            (
                t.client.live(),
                t.client.client_state().is_some_and(|s| s.dirty),
            )
        });
        self.closing.targets = tabs.iter().map(|t| t.entry.clone()).collect();
        self.closing.keep = keep;
        self.page = Page::Session;
        self.advance_close(ctx);
    }

    pub(super) fn advance_close(&mut self, ctx: &Context) {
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
                self.closing = Default::default();
                return;
            };
            let tab = &mut self.tabs[i];
            if let Some(sent) = self.closing.waiting {
                let result = tab.client.client_state().map(|s| s.quit_result);
                match result {
                    Some(QuitResult::Kept | QuitResult::Stopped) => {}
                    Some(QuitResult::Cancelled) => {
                        self.closing = Default::default();
                        self.select(i);
                        return;
                    }
                    _ if !tab.client.live()
                        || (result != Some(QuitResult::Pending)
                            && sent.elapsed() > Duration::from_secs(8)) =>
                    {
                        self.closing = Default::default();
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
                if self.tabs[i].client.request_quit(self.closing.keep) {
                    self.closing.waiting = Some(Instant::now());
                    ctx.request_repaint();
                } else {
                    self.closing = Default::default();
                    self.error =
                        "Cellix is not ready to close. Check the connection and client version."
                            .into();
                }
                return;
            }
            self.closing.waiting = None;
            self.closing.targets.pop();
            self.split = None;
            let mut tab = self.tabs.remove(i);
            tab.client.disconnect();
            if let Some(mut shell) = tab.shell.take() {
                shell.disconnect();
            }
            self.current = self.current.min(self.tabs.len().saturating_sub(1));
        }
        let window = self.closing.scope == Scope::Window;
        self.closing = Default::default();
        if self.tabs.is_empty() {
            self.focus = false;
            self.back();
            if window {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else {
            self.select(self.current);
        }
    }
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
    for _ in 0..250 {
        pump(&mut app);
        if app
            .tabs
            .iter()
            .all(|t| t.client.live() && t.client.client_state().is_some())
        {
            break;
        }
    }
    assert!(
        app.tabs
            .iter()
            .all(|t| t.client.live() && t.client.client_state().is_some())
    );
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
