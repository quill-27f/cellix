//! Opt-in guarded native screenshots with isolated settings and no network.
use super::*;

/// The design board a `notice-<option>-<light|dark>` scene shows in place of the window
/// (#127's options).
pub(crate) static BOARD: std::sync::Mutex<Option<(char, bool)>> = std::sync::Mutex::new(None);

pub(super) fn scene(ctx: &Context, scene: &str) -> std::io::Result<Desktop> {
    if let Some(rest) = scene.strip_prefix("notice-")
        && let Some((option, theme)) = rest.split_once('-')
        && let Some(option) = option.chars().next()
    {
        *BOARD.lock().unwrap() = Some((option, theme == "light"));
    }
    // All scenes can start helpers that read or update account settings.
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let root = std::env::temp_dir().canonicalize()?;
    if root.parent() != Some(std::path::Path::new("/tmp").canonicalize()?.as_path())
        || !root
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with("cx-visual-"))
        || home != root.join("home")
        || home.canonicalize()? != home
        || home.join(".config").exists()
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let dir = tempfile::Builder::new()
        .prefix("visual-")
        .tempdir()?
        .keep()
        .canonicalize()?
        // The person's long folder, for the Explorer's header (to-do 122).
        .join(if scene.starts_with("tree-header") {
            "MusicAIPDomainIntelligenceDocs"
        } else if scene == "conversation-ask-api" {
            // One of two checkouts named api, deep enough that its folder wraps on the card
            // (claude-1 on #185).
            "northwind-orchards/checkouts/winter-release-2026/one/api"
        } else {
            "orchard"
        });
    std::fs::create_dir_all(&dir)?;
    if scene == "compass" {
        let config = home.join(".config/cellix");
        std::fs::create_dir_all(&config)?;
        std::fs::write(
            config.join("settings.json"),
            serde_json::to_vec(&serde_json::json!({
                "compass":{"tracked":[{"folder":dir,"kind":"product"}]}
            }))?,
        )?;
        std::fs::create_dir_all(dir.join(".cellix"))?;
        let note = serde_json::json!({"id":"orchard-note","kind":"change","by":"agent",
            "at":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),
            "title":"Group the harvest by orchard block.","why":"Pickers work one block at a time."});
        std::fs::write(dir.join(".cellix/compass.jsonl"), format!("{note}\n"))?;
    }
    // A research project whose paper has a figure, for its figures in Compass's Research view.
    if scene == "compass-research" {
        let config = home.join(".config/cellix");
        std::fs::create_dir_all(&config)?;
        std::fs::write(
            config.join("settings.json"),
            serde_json::to_vec(&serde_json::json!({
                "compass":{"tracked":[{"folder":dir,"kind":"research"}]}
            }))?,
        )?;
        std::fs::create_dir_all(dir.join("paper/figs"))?;
        std::fs::write(
            dir.join("paper/main.tex"),
            "\\documentclass{article}\n\\begin{document}\n\\section{Results}\n\
             \\begin{figure}\n\\includegraphics[width=\\linewidth]{figs/loss}\n\
             \\caption{Loss falls with depth}\n\\end{figure}\n\\end{document}\n",
        )?;
        // A falling line on white, so the picture reads as a chart.
        let (wide, tall) = (320u32, 160u32);
        let mut pixels = vec![255u8; (wide * tall * 4) as usize];
        for x in 0..wide {
            let y = 20 + (x * (tall - 40)) / wide;
            for dy in 0..3 {
                let at = (((y + dy) * wide + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&[40, 90, 200, 255]);
            }
        }
        let mut bytes = Vec::new();
        let mut encoder = ::png::Encoder::new(&mut bytes, wide, tall);
        encoder.set_color(::png::ColorType::Rgba);
        encoder.set_depth(::png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
        writer
            .write_image_data(&pixels)
            .map_err(std::io::Error::other)?;
        writer.finish().map_err(std::io::Error::other)?;
        std::fs::write(dir.join("paper/figs/loss.png"), bytes)?;
    }
    let conversation = matches!(
        scene,
        "conversation" | "conversation-ask" | "conversation-ask-api"
    );
    if scene == "conversation-ask-api" {
        let plan = serde_json::json!({"call": {"kind": "execute", "title": "Deploy the harvest API",
            "rawInput": {"command": "make deploy"}, "locations": []}});
        // SAFETY: set before Desktop starts a thread or a server, which take it in.
        unsafe { std::env::set_var("FAKE_ACP_PLAN", plan.to_string()) };
    }
    let fake = std::env::current_dir()?.join("crates/cellix/tests/fixtures/fake_acp.py");
    let adapter = format!("python3 -I {}", fake.display());
    if conversation {
        let config = home.join(".config/cellix");
        std::fs::create_dir_all(&config)?;
        std::fs::write(
            config.join("settings.json"),
            serde_json::to_vec(
                // Python's language server turned down, so where pyright isn't installed (the
                // Linux container) its offer doesn't stand over the agent's composer.
                &serde_json::json!({"agents":[{"name":"Orchard","command":adapter,"like":"acp"}],
                    "declined_languages":["Python"]}),
            )?,
        )?;
        std::fs::write(dir.join("notes.txt"), "Pick the Gala apples first.\n")?;
    }
    let mut app = Desktop::load(dir.join("desktop.json"), ctx)?;
    app.library.theme = if scene.ends_with("-light")
        || matches!(
            scene,
            "settings"
                | "details"
                | "machine"
                | "close"
                | "exit"
                | "local-agents"
                | "guest-multi"
                | "guest-busy"
                | "reconnecting"
        ) {
        Theme::Light
    } else {
        Theme::Dark
    };
    app.appearance(ctx);
    app.library.spaces.push("Development".into());
    let mut entry = Bookmark {
        name: "Orchard".into(),
        space: "Development".into(),
        directory: dir.display().to_string(),
        kind: Kind::Local,
        host: String::new(),
        keepalive: None,
    };
    if scene.starts_with("browser-remote")
        || matches!(
            scene,
            "saving-browser" | "unsaved-browser-light" | "offline-browser"
        )
    {
        // Use the isolated scene transport underneath a remote bookmark.
        entry.kind = Kind::Ssh;
        entry.host = "dev".into();
        entry.directory = "~/dev/orchard".into();
    }
    app.space = entry.space.clone();
    app.library.bookmarks.push(Bookmark {
        directory: "~/dev/orchard".into(),
        ..entry.clone()
    });
    for (name, kind, host, path) in [
        (
            "Research environment",
            Kind::Vitrine,
            "research",
            "~/projects",
        ),
        (
            "Staging server",
            Kind::Ssh,
            "staging.example.org",
            "/srv/orchard",
        ),
    ] {
        app.library.bookmarks.push(Bookmark {
            name: name.into(),
            kind,
            host: host.into(),
            keepalive: None,
            directory: path.into(),
            space: entry.space.clone(),
        });
    }
    // notices-{shell|cellix}-{light|dark}: that scene with the offered-copy
    // row and a warning showing above the terminal.
    let notices = scene.starts_with("notices-");
    let scene = if notices {
        scene.split('-').nth(1).unwrap_or(scene)
    } else {
        scene
    };
    match scene {
        #[cfg(target_os = "macos")]
        "offline-browser" => {
            let mut client = Terminal::offline_view(Profile::Shell {
                executable: "/bin/sh".into(),
                directory: dir.clone(),
            });
            client
                .visual_view()
                .unwrap()
                .browser
                .pending_save_fixture("fixture-dev");
            app.open_client(entry, client);
            app.ask_close(closing::Scope::Workspace);
            app.confirm_close(ctx, true);
            app.save_for(std::time::Duration::from_secs(3));
            app.advance_close(ctx);
            assert!(app.tabs.is_empty());
            assert!(
                app.error.contains("retry when dev reconnects"),
                "{}",
                app.error
            );
        }
        "ssh-stopped" | "ssh-retried" | "ssh-stopped-details" => {
            let entry = app
                .library
                .bookmarks
                .iter()
                .find(|b| b.kind == Kind::Ssh)
                .unwrap()
                .clone();
            let client = Terminal::stopped_ssh(&entry, scene == "ssh-retried");
            assert!(client.ssh_server_stopped());
            app.open_client(entry, client);
            if scene == "ssh-stopped-details" {
                app.page = Page::Diagnostics;
            }
        }
        "recovery" => {
            app.library.bookmarks[0] = entry.clone();
            let client = Terminal::new(
                Profile::Local {
                    executable: std::env::current_dir()?.join("target/debug/cellix"),
                    directory: dir.clone(),
                    theme: "dark".into(),
                },
                Some("f".repeat(32)),
            );
            app.open_client(entry, client);
            // The folder exists but the requested server identity does
            // not. Capture the refusal and the explicit Reopen Folder action.
            let term = &mut app.tabs[0].client;
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !term.can_reopen_folder() {
                term.tick(ctx);
                assert!(
                    std::time::Instant::now() < until,
                    "expected Reopen Folder, got {:?}",
                    term.connection_state()
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        "launcher" => {
            app.previous = app
                .library
                .bookmarks
                .iter()
                .cloned()
                .map(|b| (b, Some("a".repeat(32))))
                .collect();
        }
        "empty" => app.library.bookmarks.clear(),
        // #127's design boards: the board stands in for the window (`BOARD`).
        name if name.starts_with("notice-") => {}
        "notifications" => app.page = Page::Notifications,
        "inbox" | "inbox-dark" => {
            app.page = Page::Notifications;
            app.library.theme = if scene == "inbox" {
                Theme::Light
            } else {
                Theme::Dark
            };
            app.appearance(ctx);
            app.alerts.preview(&app.library.bookmarks, true);
        }
        "inbox-no-tab" | "inbox-no-tab-dark" | "inbox-kernel" | "inbox-kernel-dark" => {
            app.page = Page::Notifications;
            app.library.theme = if scene.ends_with("-dark") {
                Theme::Dark
            } else {
                Theme::Light
            };
            app.appearance(ctx);
            let kernel = scene.starts_with("inbox-kernel");
            app.alerts.preview_no_tab(&app.library.bookmarks[0], kernel);
        }
        "search" => app.page = Page::Search,
        // The Machine page (#381). Its CLI reads the made-up machine CELLIX_SCENE_MACHINE
        // names (harness/linux/scenes-inner.sh), and the picture waits for its reading.
        "monitor" | "monitor-light" | "monitor-over" | "monitor-end" => {
            app.page = Page::Machine;
            app.monitor.made_up_past();
            app.monitor.to_end = scene == "monitor-end";
            app.library.theme = if scene == "monitor-light" {
                Theme::Light
            } else {
                Theme::Dark
            };
            app.appearance(ctx);
        }
        // All of the machine (#390): a workspace in its Linux box, proven by the made-up ID
        // CELLIX_SCENE_BOX gives its machine, and one on another machine. Neither is linked.
        "monitor-whole" | "monitor-whole-light" => {
            for (kind, name, host) in [
                (Kind::Vitrine, "maven", "orchard"),
                (Kind::Ssh, "atlas", "lab.example"),
            ] {
                let entry = Bookmark {
                    kind,
                    name: name.into(),
                    host: host.into(),
                    directory: format!("~/{name}"),
                    ..Bookmark::default()
                };
                let client = Terminal::stopped_ssh(&entry, false);
                app.open_client(entry, client);
            }
            app.page = Page::Machine;
            app.monitor.made_up_past();
            app.monitor.awaits = monitor::Awaits::InItsBox;
            // The list's end, where the box and what's under it stand.
            app.monitor.to_end = true;
            app.library.theme = if scene == "monitor-whole-light" {
                Theme::Light
            } else {
                Theme::Dark
            };
            app.appearance(ctx);
        }
        "settings" | "settings-notifications" => app.page = Page::Settings,
        "settings-font" => {
            app.library.appearance.font =
                cellix_render::CodeFont::new(Some("Missing Mono"), Some(18));
            app.library.appearance.interface_size = 125;
            app.page = Page::Settings;
        }
        "local-folder" => {
            for name in ["development", "design", "documents", "projects"] {
                std::fs::create_dir_all(dir.join(name))?;
            }
            app.add_workspace(Some(entry));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        "console-login" | "guest-picker" | "guest-multi" | "guest-busy" | "guest-editors"
        | "guest-setup" | "guest-failed" => {
            for name in ["development", "design", "documents", "projects"] {
                std::fs::create_dir_all(dir.join(name))?;
            }
            let mut client = if scene == "console-login" {
                Terminal::login_fixture("fixture-preview", false)
            } else if matches!(scene, "guest-busy" | "guest-setup" | "guest-failed") {
                Terminal::console_scene(scene)
            } else {
                Terminal::test_console(&dir)
            };
            if matches!(scene, "guest-multi" | "guest-editors" | "guest-picker") {
                wait_for_guest(ctx, &mut client, true);
            } else {
                settle(ctx, &mut client);
            }
            let host = Machine {
                name: "Workstation".into(),
                kind: Kind::Vitrine,
                host: "Linux".into(),
            };
            let mut entry = host.entry(&app.space);
            entry.name = "Choose folder".into();
            entry.directory.clear();
            app.library.machines.push(host);
            app.open_client(entry.clone(), client);
            if matches!(scene, "guest-multi" | "guest-editors") {
                let first = &mut app.tabs[0].client;
                first.send(b"development\r".to_vec());
                wait_for_guest(ctx, first, false);
                assert!(first.shared() && first.live());
                app.accept_guest_folders();
                app.add_workspace(Some(entry));
                let next = &mut app.tabs[1].client;
                wait_for_guest(ctx, next, true);
                assert_eq!(next.connection_state(), recovery::State::Picking);
                if scene == "guest-editors" {
                    next.send(b"design\r".to_vec());
                    wait_for_guest(ctx, next, false);
                    assert!(next.live());
                    app.accept_guest_folders();
                    app.toggle_split();
                }
            }
        }
        "machine-ready" | "machine-console" => {
            let host = Machine {
                name: "Workstation".into(),
                kind: Kind::Vitrine,
                host: "Linux".into(),
            };
            let entry = host.entry(&app.space);
            app.library.machines.push(host);
            app.remote.preview(&entry, scene != "machine-ready");
            app.page = Page::Search;
            app.machine = Some(entry);
        }
        // The servers still running on a machine, after their windows closed, with what each
        // costs, Restart and Stop; Stop asking once where it would end an agent (#107).
        "machine-servers-light"
        | "machine-servers-dark"
        | "machine-servers-stop-light"
        | "machine-servers-stop-dark" => {
            let host = Machine {
                name: "Workstation".into(),
                kind: Kind::Vitrine,
                host: "Linux".into(),
            };
            let entry = host.entry(&app.space);
            app.library.machines.push(host);
            let stop = scene.starts_with("machine-servers-stop");
            app.remote.preview(&entry, false);
            app.servers.preview(&entry, stop);
            app.page = Page::Search;
            app.machine = Some(entry);
        }
        // A machine reached through a connector that never answers, or that
        // fails at once: a workspace opened, one reopened after Keep Running,
        // and one saved, while the machine is being reached.
        "connecting" | "reconnecting" | "connect-failed" | "long-wait" => {
            use std::os::unix::fs::PermissionsExt;
            let connector = dir.join("connector");
            std::fs::write(
                &connector,
                if scene == "connect-failed" {
                    "#!/bin/sh\nexit 255\n"
                } else {
                    "#!/bin/sh\nexec sleep 120\n"
                },
            )?;
            std::fs::set_permissions(&connector, std::fs::Permissions::from_mode(0o700))?;
            let host = Machine {
                name: "Workstation".into(),
                kind: Kind::RemoteCommand,
                host: connector.display().to_string(),
            };
            let machine = host.entry(&app.space);
            app.library.machines.push(host);
            let at = |folder: &str| Bookmark {
                name: folder.into(),
                directory: format!("~/{folder}"),
                ..machine.clone()
            };
            // Room under the machine for the saved row as well.
            app.library.bookmarks.retain(|b| b.kind == Kind::Local);
            app.library.bookmarks.push(at("notes"));
            app.open(at("workplace"), None);
            app.open(at("garden"), Some("c".repeat(32)));
            if scene == "long-wait" {
                // Past 20 s with no answer: the pane says whom it waits for, with Cancel.
                for tab in &mut app.tabs {
                    tab.client
                        .pretend_waited(std::time::Duration::from_secs(24));
                }
            }
            app.browse_machine(machine.clone(), ctx);
            for _ in 0..100 {
                if scene != "connect-failed"
                    || (app
                        .tabs
                        .iter()
                        .all(|t| t.client.connection_state().couldnt_connect().is_some())
                        && matches!(
                            app.remote.reach(&machine),
                            remote_sessions::Reach::Failed(_)
                        ))
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                for tab in &mut app.tabs {
                    tab.tick(ctx);
                }
                app.remote.poll(&app.library, &app.space);
            }
            app.select(usize::from(scene == "reconnecting"));
        }
        "new-ssh" => {
            app.edit_machine(None);
            app.draft.host = "staging.example.org".into();
        }
        "new-machine" => {
            app.edit_machine(None);
            app.draft.kind = Kind::Vitrine;
            app.draft.host = "Linux".into();
            app.draft.name = "Workstation".into();
        }
        "profile" => {
            app.edit(Kind::Ssh, None);
            app.draft.name = "Orchard staging".into();
            app.draft.host = "staging.example.org".into();
            app.draft.directory = "/srv/orchard".into();
        }
        "browser"
        | "saving-browser"
        | "unsaved-browser-light"
        | "browser-flow"
        | "browser-light"
        | "browser-error"
        | "browser-options"
        | "browser-extensions"
        | "browser-extensions-light"
        | "browser-extensions-review"
        | "browser-extensions-review-light"
        | "browser-find-light"
        | "browser-emulating"
        | "browser-emulating-light"
        | "browser-approval"
        | "browser-approval-light"
        | "browser-project-approval"
        | "browser-project-approval-light"
        | "browser-remote"
        | "browser-remote-light"
        | "browser-inspect"
        | "browser-elements"
        | "browser-network"
        | "conversation"
        | "wants"
        | "wants-light"
        | "restart-dark"
        | "restart-light"
        | "conversation-ask"
        | "conversation-ask-api"
        | "native-dialog"
        | "workspace-appearance"
        | "scope-machine"
        | "scope-workspace"
        | "scope-window"
        | "window-keyboard"
        | "workspace-font-light"
        | "native-menu"
        | "native-menu-light"
        | "native-palette"
        | "local-agents"
        | "agents"
        | "monitor-sidebar"
        | "pair"
        | "cellix"
        | "upload-dark"
        | "upload-light"
        | "ports-dark"
        | "ports-light"
        | "shell"
        | "compass"
        | "compass-research"
        | "split"
        | "split-menu"
        | "split-menu-on"
        | "split-chooser"
        | "split-pane"
        | "split-pane-light"
        | "focus"
        | "dock"
        | "details"
        | "restart-menu"
        | "restart-hung"
        | "restart-ending"
        | "restart-done"
        | "restart-failed"
        | "close"
        | "machine"
        | "exit"
        | "remove"
        | "bar-hover-light"
        | "bar-hover-dark"
        | "offer-dark"
        | "offer-installed-dark"
        | "offer-hover-light"
        | "offer-narrow-dark"
        | "offer-again-dark"
        | "tree-header-hover-light"
        | "tree-header-hover-dark"
        | "tree-header-narrow-light"
        | "tree-header-tiny-light"
        | "tree-header-wide-light" => {
            std::fs::write(
                dir.join("harvest.py"),
                r#""""Plan the next harvest by orchard block."""

def ready(blocks, threshold=80):
    for name, ripeness in blocks.items():
        if ripeness >= threshold:
            yield name


if __name__ == "__main__":
    orchard = {
        "Gala": 84,
        "Honeycrisp": 72,
        "Fuji": 91,
    }
    for block in ready(orchard):
        print(f"Ready to pick · {block}")
"#,
            )?;
            if scene.starts_with("bar-hover")
                || scene.starts_with("tree-header")
                || scene == "offer-narrow-dark"
            {
                // The person's pictures: a branch named mainline, nothing open, the pointer
                // on the branch (to-do 121); a long folder's header (122); a long branch that
                // leaves the offer room only for its version (#109).
                let branch = if scene.starts_with("tree-header") {
                    "feature/harvest-planning-by-orchard-block"
                } else if scene == "offer-narrow-dark" {
                    "feature/harvest-planning-q3"
                } else {
                    "mainline"
                };
                let made = std::process::Command::new("git")
                    .args(["init", "-q", "-b", branch])
                    .current_dir(&dir)
                    .status()?;
                assert!(made.success());
            }
            // The sidebar's scenes stand on a shell's workspace, which starts no server.
            let shell = matches!(scene, "shell" | "wants" | "wants-light");
            let profile = if !shell {
                Profile::Local {
                    executable: std::env::current_dir()?.join("target/debug/cellix"),
                    directory: dir.clone(),
                    theme: app.library.theme.argument(),
                }
            } else {
                Profile::Shell {
                    executable: "/bin/sh".into(),
                    directory: dir.clone(),
                }
            };
            if scene == "workspace-font-light" {
                app.library.appearance.font = cellix_render::CodeFont::new(Some("Menlo"), Some(18));
                crate::style::fonts_for(ctx, app.library.appearance.font.resolved());
            }
            if scene == "window-keyboard" {
                app.library.keyboard.mac = true;
                app.library
                    .keyboard
                    .keybindings
                    .insert("Agent: Ask Agent".into(), vec!["Cmd+K".into()]);
            }
            let mut client = Terminal::configured(profile, None, true, Some(&app.library));
            ready(ctx, &mut client);
            if let Some(view) = client.visual_view() {
                use cellix_wire::{ClientMsg, WireCommand};
                let action = if scene == "local-agents" {
                    Some(WireCommand::Run("Agent: List Agents".into()))
                } else if scene.starts_with("bar-hover") || scene.starts_with("tree-header") {
                    None
                } else {
                    Some(WireCommand::OpenFile("harvest.py".into()))
                };
                if let Some(action) = action {
                    assert!(view.send(&ClientMsg::Command(action)));
                }
                if !scene.starts_with("compass") {
                    settle(ctx, &mut client);
                }
                if scene.starts_with("scope-") {
                    use cellix_wire::SettingsScope;
                    let (scope, word) = match scene {
                        "scope-window" => (SettingsScope::Window, "Desktop Settings"),
                        "scope-workspace" => (SettingsScope::Workspace, "Side pane"),
                        _ => (SettingsScope::Machine, "rust-analyzer"),
                    };
                    assert!(client.open_scope(scope));
                    settle(ctx, &mut client);
                    let grid = client.visual_view().unwrap().grid().unwrap();
                    assert!(
                        grid.paint.iter().any(|paint| matches!(paint,
                            cellix_render::Paint::Text { text, .. } if text == word
                        )) || grid.text().contains(word),
                        "{}",
                        grid.text()
                    );
                }
                if scene == "window-keyboard" {
                    use cellix_wire::{Input, Key};
                    client.open_settings();
                    settle(ctx, &mut client);
                    let view = client.visual_view().unwrap();
                    for key in [Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Enter] {
                        assert!(view.send(&ClientMsg::Input(Input::Key {
                            key,
                            mods: Default::default(),
                            repeat: false
                        })));
                    }
                    settle(ctx, &mut client);
                    #[cfg(target_os = "macos")]
                    assert!(client.claims_search_key(true));
                    let grid = client.visual_view().unwrap().grid().unwrap();
                    for label in ["Click a command's keys to change them.", "Cmd+K"] {
                        assert!(
                            grid.text().contains(label)
                                || grid.paint.iter().any(|paint| matches!(paint,
                                    cellix_render::Paint::Text { text, .. } if text == label
                                )),
                            "{}",
                            grid.text()
                        );
                    }
                }
                if scene == "workspace-appearance" {
                    client.open_settings();
                    settle(ctx, &mut client);
                    let grid = client.visual_view().unwrap().grid().unwrap();
                    // The cells under a proportional button only hold as
                    // many characters as it spans. Check the painted label.
                    assert!(
                        grid.paint.iter().any(|paint| matches!(paint,
                            cellix_render::Paint::Text { text, .. } if text == "Desktop Settings"
                        )),
                        "{}",
                        grid.text()
                    );
                }
            } else if scene == "local-agents" {
                client.send(b"\x1b[112;6u".to_vec());
                settle(ctx, &mut client);
                client.send(b"List Agents\r".to_vec());
                settle(ctx, &mut client);
            } else if !shell {
                client.send(vec![16]);
                std::thread::sleep(std::time::Duration::from_millis(180));
                client.send(b"harvest.py".to_vec());
                std::thread::sleep(std::time::Duration::from_millis(180));
                client.send(vec![13]);
            } else {
                client.send(
                    b"PS1='orchard $ '; clear\rcat harvest.py\rpython3 harvest.py\r".to_vec(),
                );
            }
            #[cfg(target_os = "macos")]
            if scene == "browser-flow" {
                // The live proof owns the loopback server and this private
                // project. Never grant a site in the person's own profile.
                let port: u16 = std::env::var("CELLIX_FIXTURE_PORT")
                    .unwrap()
                    .parse()
                    .unwrap();
                let view = client.visual_view().expect("direct connection");
                view.browser.fixture(port);
                std::fs::write(home.join("ready"), dir.to_string_lossy().as_bytes())?;
            }
            #[cfg(target_os = "macos")]
            if matches!(
                scene,
                "browser"
                    | "browser-light"
                    | "browser-error"
                    | "browser-options"
                    | "browser-extensions"
                    | "browser-extensions-light"
                    | "browser-extensions-review"
                    | "browser-extensions-review-light"
                    | "browser-find-light"
                    | "browser-emulating"
                    | "browser-emulating-light"
                    | "browser-approval"
                    | "browser-approval-light"
                    | "browser-project-approval"
                    | "browser-project-approval-light"
                    | "browser-remote"
                    | "browser-remote-light"
                    | "browser-inspect"
                    | "browser-elements"
                    | "browser-network"
            ) {
                let view = client.visual_view().expect("direct connection");
                view.browser
                    .request("https://docs.example/growing".into(), None);
                let url = if scene.starts_with("browser-project-") {
                    "http://localhost:5173/harvest"
                } else {
                    "https://orchard.example/harvest"
                };
                view.browser.request(url.into(), Some("Claude Code".into()));
                view.browser.sample(scene);
            }
            // The card asking to run a command is pictured at the window's own size, laid out
            // first once its tab is in, below.
            if conversation && scene != "conversation-ask-api" {
                show_conversation(
                    ctx,
                    &mut client,
                    adapter.clone(),
                    scene == "conversation",
                    false,
                );
            }
            if scene.starts_with("native-") {
                use cellix_render::RegionKind;
                use cellix_wire::{ClientMsg, Input, Key, Mods, MouseKind, WireCommand};
                let view = client.visual_view().expect("direct connection");
                let wanted = match scene {
                    "native-dialog" => {
                        assert!(view.send(&ClientMsg::Input(Input::Text("# picked".to_owned()))));
                        assert!(view.send(&ClientMsg::Command(WireCommand::Run(
                            "View: Close Tab".into()
                        ))));
                        RegionKind::Dialog
                    }
                    "native-menu" | "native-menu-light" => {
                        let tab = view
                            .grid()
                            .unwrap()
                            .regions()
                            .iter()
                            .find(|r| {
                                matches!(r.kind, RegionKind::Tab { .. })
                                    && r.label.as_deref() == Some("harvest.py")
                            })
                            .expect("file tab");
                        let x =
                            (tab.bounds.x + tab.bounds.w / 2) as f32 / cellix_render::UNIT as f32;
                        let y =
                            (tab.bounds.y + tab.bounds.h / 2) as f32 / cellix_render::UNIT as f32;
                        assert!(view.send(&ClientMsg::Input(Input::Mouse {
                            steps: 1,
                            kind: MouseKind::Right,
                            x,
                            y,
                            mods: Mods::default()
                        })));
                        RegionKind::Menu
                    }
                    _ => {
                        assert!(view.send(&ClientMsg::Input(Input::Key {
                            key: Key::Char('p'),
                            mods: Mods {
                                ctrl: true,
                                shift: true,
                                ..Default::default()
                            },
                            repeat: false
                        })));
                        RegionKind::Menu
                    }
                };
                let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
                while !client
                    .visual_view()
                    .and_then(|v| v.grid())
                    .is_some_and(|grid| grid.regions().iter().any(|r| r.kind == wanted))
                {
                    client.tick(ctx);
                    assert!(std::time::Instant::now() < until, "missing {wanted:?}");
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
            if matches!(scene, "agents" | "pair") {
                for _ in 0..if scene == "agents" { 2 } else { 1 } {
                    if let Some(view) = client.visual_view() {
                        use cellix_wire::{ClientMsg, Input, Key, Mods};
                        view.send(&ClientMsg::Input(Input::Key {
                            key: Key::Char('l'),
                            mods: Mods {
                                ctrl: true,
                                alt: true,
                                ..Default::default()
                            },
                            repeat: false,
                        }));
                    } else {
                        client.send(b"\x1b[108;7u".to_vec());
                    }
                }
            }
            if scene.starts_with("upload-") {
                // A 300 MB file part way up: the line says how far, with Cancel.
                if let Some(view) = client.visual_view() {
                    view.picture_upload("orchard-survey.mov", 300 * 1024 * 1024, 123 * 1024 * 1024);
                }
            }
            if scene.starts_with("ports") {
                // A window that forwards two ports of the workspace's machine, and the Ports
                // tab those rows stand in.
                if let Some(view) = client.visual_view() {
                    use cellix_wire::{ClientMsg, Forward, WireCommand};
                    view.send(&ClientMsg::Forwards(vec![
                        Forward {
                            remote: 5173,
                            local: 51173,
                        },
                        Forward {
                            remote: 8080,
                            local: 51080,
                        },
                    ]));
                    view.send(&ClientMsg::Command(WireCommand::Run(
                        "View: Show Ports".into(),
                    )));
                }
                let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
                while !client
                    .visual_view()
                    .and_then(|v| v.grid())
                    .is_some_and(|grid| grid.text().contains("PORTS · 2"))
                {
                    client.tick(ctx);
                    assert!(
                        std::time::Instant::now() < until,
                        "the Ports tab never listed the forwards"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
            if shell {
                settle(ctx, &mut client);
            }
            app.library.bookmarks[0] = entry.clone();
            app.tabs.push(Tab {
                entry,
                client,
                in_shell: false,
                shell_focus: false,
                shell: None,
                disconnected: false,
            });
            app.select(0);
            if scene == "conversation-ask-api" {
                // Before the window's first frame the server draws for the size Desktop says
                // when it knows none, 100 by 32, and the card's Allow stood there and was gone
                // at the window's real size, a foot pane of 83 by 18: the picture passed with
                // Deny alone (claude-gate, claude-1). Laid out first, as a person sees it.
                lay_out_window(ctx, &mut app);
                show_conversation(ctx, &mut app.tabs[0].client, adapter, false, true);
            }
            if scene.starts_with("wants") {
                // What each workspace wants, under its name and tinted while it waits (#171):
                // two asks in this one, a failed run and a finished turn not yet seen.
                app.alerts.preview(&app.library.bookmarks, false);
            }
            if notices {
                app.tabs[0].client.show_notices();
            }
            if scene.starts_with("tree-header") {
                // The sidebar dragged narrow or wide by its edge, as a person drags it.
                let columns = if scene.contains("tiny") {
                    20.0
                } else if scene.contains("narrow") {
                    30.0
                } else {
                    62.0
                };
                drag_sidebar(ctx, &mut app.tabs[0].client, columns);
            }
            // The pointer resting on the bottom bar's branch, or the Explorer's branch picker.
            let point = if scene.starts_with("bar-hover") {
                Some("mainline")
            } else if scene.starts_with("tree-header-hover") {
                Some("Switch Branch")
            } else {
                None
            };
            // The offer of a newer Cellix is Desktop's, drawn over the server's bar as it's
            // shown, so there's no item of the server's to wait for (#109).
            if scene == "offer-hover-light" {
                *POINT_AT.lock().unwrap() = Some(crate::cellix_view::offer::PRESS);
            }
            if scene == "offer-installed-dark" {
                // Both Desktop and the running server know about the update. Wait for
                // the server's own action before capturing the bottom bar.
                let program = std::fs::File::open(root.join("installed"))?;
                let client = &mut app.tabs[0].client;
                let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
                while !client
                    .visual_view()
                    .and_then(|v| v.grid())
                    .is_some_and(|grid| {
                        grid.regions()
                            .iter()
                            .any(|r| r.label.as_deref() == Some(crate::cellix_view::offer::PRESS))
                    })
                {
                    assert!(std::time::Instant::now() < until, "no server update offer");
                    program.set_modified(std::time::SystemTime::now())?;
                    settle(ctx, client);
                }
            }
            // After the offer's restart, an older window started its Cellix's server again:
            // said in the offer's place.
            if scene == "offer-again-dark"
                && let Some(view) = app.tabs[0].client.visual_view()
            {
                view.offer_restarted = true;
            }
            if let Some(label) = point {
                *POINT_AT.lock().unwrap() = Some(label);
                let tab = &mut app.tabs[0];
                let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
                while !tab
                    .client
                    .visual_view()
                    .and_then(|v| v.grid())
                    .is_some_and(|grid| {
                        grid.regions()
                            .iter()
                            .any(|r| r.label.as_deref() == Some(label))
                    })
                {
                    tab.client.tick(ctx);
                    assert!(std::time::Instant::now() < until, "no {label} to point at");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            match scene {
                "restart-dark" | "restart-light" => {
                    // An update to the CLI, newer than this build, whichever the theme.
                    let built = semver::Version::parse(env!("CARGO_PKG_VERSION"))
                        .map_err(std::io::Error::other)?;
                    let newer = semver::Version::new(built.major, built.minor + 1, 0);
                    app.updates.installed("Cellix CLI", newer);
                }
                "compass" => {
                    // Show the machine switcher using a second isolated local CLI.
                    let other = dir.join("research");
                    std::fs::create_dir(&other)?;
                    let mut client = Terminal::new(
                        Profile::Local {
                            executable: std::env::current_dir()?.join("target/debug/cellix"),
                            directory: other,
                            theme: app.library.theme.argument(),
                        },
                        None,
                    );
                    ready(ctx, &mut client);
                    app.tabs.push(Tab {
                        entry: app.library.bookmarks[1].clone(),
                        client,
                        in_shell: false,
                        shell_focus: false,
                        shell: None,
                        disconnected: false,
                    });
                    app.page = Page::Compass;
                    let tab = &mut app.tabs[0];
                    tab.client.set_compass(true);
                    if tab.client.visual_view().is_some() {
                        let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
                        loop {
                            tab.client.tick(ctx);
                            if tab.client.compass_state() == Some(true)
                                && tab
                                    .client
                                    .visual_view()
                                    .and_then(|v| v.grid())
                                    .is_some_and(|grid| grid.paint.iter().any(|paint| matches!(paint,
                                        cellix_render::Paint::Text { text, .. } if text.contains("1 needs you")
                                    )) && grid.text().contains("1 decision or change"))
                            {
                                break;
                            }
                            assert!(
                                std::time::Instant::now() < until,
                                "All projects did not show the sample note: {:?}",
                                tab.client
                                    .visual_view()
                                    .and_then(|v| v.grid())
                                    .map(|g| g.text())
                            );
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                    } else {
                        settle(ctx, &mut tab.client);
                    }
                    app.compass_target = Some((tab.entry.clone(), None));
                }
                // A research paper's figures in Compass's Research view, as the state window
                // is sent them decoded for its cell (wire 1.43).
                "compass-research" => {
                    app.page = Page::Compass;
                    app.tabs[0].client.set_compass(true);
                    // The steps run before the window's first frame, which is what lays its
                    // view out: without that the server drew for the size Desktop says when
                    // it knows none, 100 by 32, and the picture showed those rows at the
                    // window's Airy height, cut at Table 1 with the figures under it. The
                    // window is laid out first, as it is before anything a person sees.
                    lay_out_window(ctx, &mut app);
                    let tab = &mut app.tabs[0];
                    research_figures(ctx, &mut tab.client);
                    app.compass_target = Some((tab.entry.clone(), None));
                }
                "focus" => app.focus = true,
                #[cfg(target_os = "macos")]
                "saving-browser" | "unsaved-browser-light" => {
                    let view = app.tabs[0].client.visual_view().unwrap();
                    view.browser.pending_save_fixture("fixture-dev");
                    app.ask_close(closing::Scope::Window);
                    app.confirm_close(ctx, true);
                    app.save_for(std::time::Duration::from_millis(
                        if scene == "saving-browser" { 600 } else { 3500 },
                    ));
                }
                "close" => app.page = Page::Close,
                "remove" => app.removing = Some(app.library.bookmarks[1].clone()),
                "details" => app.page = Page::Diagnostics,
                // Restart Workspace Server (#116): the row's menu, the question for a server
                // that doesn't answer, and what the workspace's banner says after.
                "restart-menu" => app.open_row_menu = true,
                "restart-hung" => {
                    app.hung = vec![crate::restart::Hung::new(
                        app.tabs[0].entry.clone(),
                        "Unsaved edits in Orchard will be lost, and so will any agent’s \
                         conversation or terminal that runs in the server itself; claude-1 keeps \
                         running."
                            .into(),
                        "4242-1797500000-88".into(),
                    )];
                }
                // A restart that would end what can't move to a new server (restart review, 3).
                "restart-ending" => {
                    app.hung = vec![crate::restart::Hung::ending(
                        app.tabs[0].entry.clone(),
                        &[
                            "Claude Code's conversation".into(),
                            "the shell in Terminal 2".into(),
                        ],
                    )];
                }
                "restart-done" => {
                    app.tabs[0].client.restart = Some(crate::terminal::Restart::Done(
                        "Workspace server restarted · Unsaved edits were lost; claude-1 kept \
                         running"
                            .into(),
                    ));
                }
                "restart-failed" => {
                    app.tabs[0].client.restart = Some(crate::terminal::Restart::Failed {
                        reason: "The server didn't step down".into(),
                        command: crate::restart::next_step(&app.tabs[0].entry),
                        on: "in a terminal".into(),
                    });
                }
                "machine" => {
                    // Show the sample location, keeping the real transport in its private folder.
                    let saved = Bookmark {
                        directory: "~/dev/orchard".into(),
                        ..app.tabs[0].entry.clone()
                    };
                    app.library.bookmarks[0] = saved.clone();
                    app.tabs[0].entry = saved.clone();
                    app.browse_machine(saved, ctx);
                }
                "dock" | "split" | "exit" | "split-menu" | "split-menu-on" | "split-chooser"
                | "split-pane" | "split-pane-light" => {
                    let mut shell = Terminal::new(
                        Profile::Shell {
                            executable: "/bin/sh".into(),
                            directory: dir.clone(),
                        },
                        None,
                    );
                    for _ in 0..15 {
                        shell.tick(ctx);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    shell.send(b"PS1='orchard $ '; clear\rpython3 harvest.py\r".to_vec());
                    settle(ctx, &mut shell);
                    if !scene.starts_with("split") {
                        app.tabs[0].in_shell = true;
                        app.tabs[0].shell_focus = true;
                        app.tabs[0].shell = Some(shell);
                        if scene == "exit" {
                            let tab = &mut app.tabs[0];
                            tab.tick(ctx);
                            let identity = tab.client.identity().unwrap().to_owned();
                            tab.shell.as_mut().unwrap().send(b"exit\r".to_vec());
                            for _ in 0..150 {
                                tab.tick(ctx);
                                if tab.shell.is_none() {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_millis(20));
                            }
                            assert!(tab.shell.is_none() && !tab.in_shell && !tab.shell_focus);
                            assert!(
                                tab.client.live()
                                    && tab.client.identity() == Some(identity.as_str())
                            );
                        }
                    } else {
                        let entry = Bookmark {
                            name: "Terminal".into(),
                            kind: Kind::Shell,
                            ..app.tabs[0].entry.clone()
                        };
                        app.tabs.push(Tab {
                            entry,
                            client: shell,
                            in_shell: false,
                            shell_focus: false,
                            shell: None,
                            disconnected: false,
                        });
                        app.library.sidebar_hidden = true;
                        match scene {
                            // The menu of a window with two workspaces and no split, open.
                            "split-menu" => app.show_split_menu(ctx, None),
                            // With the split on, the menu that changes it, and its chooser.
                            "split-menu-on" => {
                                app.toggle_split();
                                app.show_split_menu(ctx, None);
                            }
                            "split-chooser" => {
                                app.toggle_split();
                                app.show_split_menu(ctx, Some(1));
                            }
                            // A half that is all side pane, its header the half's top row (#289).
                            "split-pane" | "split-pane-light" => {
                                maximize_pane(ctx, &mut app.tabs[0].client);
                                app.toggle_split();
                            }
                            _ => app.toggle_split(),
                        }
                    }
                }
                _ => {}
            }
        }
        // quit-{workspace|machine|window}-{jobs|nokeep|idle|idlekeep}-{light|dark}
        quit if quit.starts_with("quit-") => {
            let parts: Vec<_> = quit.split('-').collect();
            let [_, scope, work, _] = parts[..] else {
                return Err(std::io::ErrorKind::InvalidInput.into());
            };
            let state = match work {
                "jobs" => (true, true),
                "nokeep" => (false, true),
                "idlekeep" => (true, false),
                _ => (false, false),
            };
            let json = format!(
                r#"{{"can_keep":{},"has_jobs":{},"dirty":false,"quit_result":"idle"}}"#,
                state.0, state.1
            );
            for (name, kind, host, ends) in [
                (
                    "Orchard",
                    Kind::Local,
                    "",
                    &["claude-1", "npm run watch:integration-tests"][..],
                ),
                ("Cider press", Kind::Local, "", &["codex-2"][..]),
                (
                    "Staging server",
                    Kind::Ssh,
                    "staging.example.org",
                    // Long enough to wrap, with a path that has no space to break at.
                    &[
                        "python3 scripts/replay_events.py --since=2026-12-01 --out=/srv/orchard/replays/december-full-run-with-retries.jsonl",
                        "tail -f /var/log/orchard/worker.log",
                    ][..],
                ),
            ] {
                let folder = if name == entry.name {
                    app.library.bookmarks[0].directory.clone()
                } else if kind == Kind::Local {
                    let path = dir.join(name.to_lowercase().replace(' ', "-"));
                    std::fs::create_dir_all(&path)?;
                    path.display().to_string()
                } else {
                    "/srv/orchard".into()
                };
                app.tabs.push(Tab {
                    entry: Bookmark {
                        name: name.into(),
                        space: entry.space.clone(),
                        directory: folder,
                        kind,
                        host: host.into(),
                        keepalive: None,
                    },
                    // Clear the simulated login prompt before showing local tabs.
                    client: {
                        let mut client =
                            Terminal::stand_in(&json, r"printf '\033[2J\033[H'; sleep 30", "");
                        // What its server says Stop would end, where something runs.
                        if state.1 {
                            client.pretend_stop(ends);
                        }
                        client
                    },
                    in_shell: false,
                    shell_focus: false,
                    shell: None,
                    disconnected: false,
                });
            }
            app.select(0);
            app.ask_close(match scope {
                "window" => closing::Scope::Window,
                "machine" => closing::Scope::Machine,
                _ => closing::Scope::Workspace,
            });
        }
        _ => return Err(std::io::ErrorKind::InvalidInput.into()),
    }
    if matches!(
        scene,
        "close" | "details" | "ssh-stopped-details" | "remove" | "local-folder"
    ) || matches!(scene, "saving-browser" | "unsaved-browser-light")
        || scene.starts_with("quit-")
        || scene.starts_with("restart-")
    {
        // Glow reads the first presented frame. Measure the floating area
        // in a scratch context so that frame already contains the dialog.
        let scratch = Context::default();
        style::install(&scratch);
        app.appearance(&scratch);
        let mut output = scratch.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024., 640.),
                )),
                ..Default::default()
            },
            |ui| {
                if matches!(scene, "saving-browser" | "unsaved-browser-light") {
                    #[cfg(target_os = "macos")]
                    app.advance_close(&scratch);
                } else if scene == "local-folder" {
                    app.picker.as_mut().unwrap().show(&scratch);
                } else if matches!(scene, "restart-hung" | "restart-ending") {
                    app.hung_dialog(&scratch);
                } else if scene == "restart-menu" {
                    // The menu's area, measured in a whole frame of its own.
                    app.draw(ui);
                } else if scene.starts_with("restart-") {
                    app.restart_dialog(&scratch);
                } else if scene == "remove" {
                    app.removal_dialog(&scratch);
                } else {
                    app.session_dialog(&scratch);
                }
            },
        );
        output.textures_delta.clear();
        if scene == "restart-menu" {
            // A menu's first frame only sizes it, unseen: a second shows it.
            let mut again = scratch.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024., 640.),
                    )),
                    ..Default::default()
                },
                |ui| app.draw(ui),
            );
            again.textures_delta.clear();
        }
        let areas = scratch.memory(|m| m.areas().clone());
        ctx.memory_mut(|m| *m.areas_mut() = areas);
    }
    // The Machine page beside a workspace whose server says memory is short.
    if scene == "monitor-sidebar" {
        app.page = Page::Machine;
        app.monitor.made_up_past();
        app.monitor.awaits = monitor::Awaits::Sign;
    }
    Ok(app)
}

fn wait_for_guest(ctx: &Context, client: &mut Terminal, picker: bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        client.tick(ctx);
        if picker {
            if client.connection_state() == recovery::State::Picking {
                return;
            }
        } else if client.live() && client.visual_view().is_some() {
            return;
        }
        assert!(
            std::time::Instant::now() < end,
            "Guest did not open, {:?}",
            client.connection_state()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn ready(ctx: &Context, term: &mut Terminal) {
    if term.visual_view().is_none() {
        return settle(ctx, term);
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !term.live() || term.compass_state().is_none() {
        term.tick(ctx);
        assert!(
            std::time::Instant::now() < until,
            "Desktop did not receive a grid and summary"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn settle(ctx: &Context, term: &mut Terminal) {
    for _ in 0..50 {
        term.tick(ctx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Says beside the scene's picture, in `<picture>.scale`, the scale of the screen it's drawn on,
/// as it changes: cellix-air measures in a 2x picture's pixels and refuses another, and a
/// locked Mac draws a scene at 1x (43 findings that weren't there, 2026-12-21).
pub(crate) fn note_scale(ctx: &Context) {
    static NOTED: std::sync::Mutex<Option<f32>> = std::sync::Mutex::new(None);
    let Some(scale) = ctx.native_pixels_per_point() else {
        return;
    };
    let mut noted = NOTED.lock().unwrap();
    if *noted == Some(scale) {
        return;
    }
    *noted = Some(scale);
    for name in ["EFRAME_SCREENSHOT_TO", "CELLIX_SCENE_CAPTURE"] {
        if let Some(picture) = std::env::var_os(name) {
            let beside = std::path::Path::new(&picture).with_extension("scale");
            let _ = std::fs::write(beside, format!("{scale}\n"));
        }
    }
}

pub(crate) static CAPTURE_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// A native page needs several frames to finish loading and return its
/// snapshot, so the usual second-frame screenshot would miss it.
#[cfg(target_os = "macos")]
pub(crate) fn browser_capture(ctx: &Context) {
    capture(ctx, "Browser");
}

/// Takes the scene's picture once it's ready, rather than eframe's own on its second pass,
/// to `CELLIX_SCENE_CAPTURE`, then closes as a finished scene does, on every Unix.
pub(crate) fn capture(ctx: &Context, what: &str) {
    static REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if REQUESTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    eprintln!("{what} scene ready, requesting the Desktop screenshot");
    let target = std::env::var_os("CELLIX_SCENE_CAPTURE").unwrap();
    let repaint = ctx.clone();
    let what = what.to_string();
    ctx.request_screenshot(move |image| {
        eprintln!("{what} scene received the Desktop screenshot, encoding PNG");
        let file = std::fs::File::create(target).unwrap();
        let mut encoder = png::Encoder::new(file, image.width() as u32, image.height() as u32);
        // A debug PNG encode can outlast the scene deadline under load
        // after Chromium has already produced the right page.
        encoder.set_compression(png::Compression::Fast);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let bytes: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
        writer.write_image_data(&bytes).unwrap();
        writer.finish().unwrap();
        // Close through the visual app's normal shutdown so browser views
        // and helpers release their profile before its temporary home goes.
        CAPTURE_READY.store(true, std::sync::atomic::Ordering::Release);
        repaint.request_repaint();
    });
}

/// `read_command`: the card asks to run a command, which the picture shows, read through to
/// a lit Allow, or fails: it can't pass on a card that hides what it asks (claude-1).
fn show_conversation(
    ctx: &Context,
    client: &mut Terminal,
    adapter: String,
    allow: bool,
    read_command: bool,
) {
    use cellix_wire::{ClientMsg, Input, Key, Mods, MouseKind, WireCommand};
    let send = |client: &mut Terminal, msg| assert!(client.visual_view().unwrap().send(&msg));
    let wait = |client: &mut Terminal, words: &str| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            client.tick(ctx);
            let grid = client.visual_view().unwrap().grid().unwrap();
            for y in (0..grid.height()).rev() {
                let line = grid.row_text(y);
                if let Some(at) = line.rfind(words) {
                    return (line[..at].chars().count() as f32 + 1., y as f32 + 0.5);
                }
            }
            assert!(
                std::time::Instant::now() < end,
                "missing {words} in {}",
                grid.text()
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    };
    let click = |client: &mut Terminal, words: &str| {
        let (x, y) = wait(client, words);
        for kind in [MouseKind::Left, MouseKind::Up] {
            send(
                client,
                ClientMsg::Input(Input::Mouse {
                    steps: 1,
                    kind,
                    x,
                    y,
                    mods: Mods::default(),
                }),
            );
        }
    };
    send(client, ClientMsg::Command(WireCommand::StartAgent(adapter)));
    wait(client, "Enter to send");
    // At the window's own size the box has no row for + File; the command's card doesn't need
    // the file, as the stand-in asks it whatever it's sent.
    if !read_command {
        click(client, "+ File");
        wait(client, "harvest.py ×");
    }
    send(
        client,
        ClientMsg::Input(Input::Text("Please edit the harvest notes.".into())),
    );
    send(
        client,
        ClientMsg::Input(Input::Key {
            key: Key::Enter,
            mods: Mods::default(),
            repeat: false,
        }),
    );
    wait(client, "Always Allow");
    if read_command {
        wait(client, "make deploy");
        // Lit: Always Allow drawn as Deny is, not dimmed while rows are unread.
        let lit = |client: &mut Terminal| {
            let grid = client.visual_view().unwrap().grid().unwrap();
            (0..grid.height()).rev().find_map(|y| {
                let line = grid.row_text(y);
                let deny = line.rfind("Deny")?;
                let always = line.rfind("Always Allow")?;
                let x = |at: usize| line[..at].chars().count() as u16;
                Some(grid.cell(x(deny), y).style.fg == grid.cell(x(always), y).style.fg)
            }) == Some(true)
        };
        let end = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while !lit(client) {
            assert!(
                std::time::Instant::now() < end,
                "Allow never lit: {}",
                client.visual_view().unwrap().grid().unwrap().text()
            );
            // A row stands its time before it's read; then the next page of the well.
            for _ in 0..30 {
                client.tick(ctx);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if !lit(client) {
                send(
                    client,
                    ClientMsg::Input(Input::Key {
                        key: Key::PageDown,
                        mods: Mods::default(),
                        repeat: false,
                    }),
                );
            }
        }
    }
    if allow {
        click(client, "Allow");
        wait(client, "Discard");
        wait(client, "Done.");
        click(client, "+ File");
        wait(client, "harvest.py ×");
        let draft = "Check the harvest totals.";
        send(client, ClientMsg::Input(Input::Text(draft.into())));
        wait(client, draft);
        let before = client.visual_view().unwrap().grid().unwrap().caret;
        send(
            client,
            ClientMsg::Input(Input::Key {
                key: Key::Left,
                mods: Mods {
                    cmd: true,
                    shift: true,
                    ..Default::default()
                },
                repeat: false,
            }),
        );
        let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while client.visual_view().unwrap().grid().unwrap().caret == before {
            assert!(std::time::Instant::now() < end, "message selection missing");
            client.tick(ctx);
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}

/// A scene's pointer, resting on the status item of this label as a person's would: Desktop
/// lights what's under its own pointer (to-do 121).
pub(crate) static POINT_AT: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// Moves the pointer onto `POINT_AT`'s item, where the scene asked for one.
pub(super) fn rest_pointer(ctx: &Context, app: &mut Desktop, raw: &mut egui::RawInput) {
    let Some(label) = *POINT_AT.lock().unwrap() else {
        return;
    };
    let current = app.current;
    let Some(view) = app
        .tabs
        .get_mut(current)
        .and_then(|t| t.client.visual_view())
    else {
        return;
    };
    let Some(layout) = view.layout() else {
        return;
    };
    let Some((r, drop)) = view.grid().and_then(|grid| {
        // The offer of a newer Cellix, which Desktop draws on the bar it shows (#109).
        let offer = (label == crate::cellix_view::offer::PRESS)
            .then(|| view.offer_drawn())
            .flatten()
            .map(|(_, y, at, end)| {
                cellix_render::Bounds::cells(f32::from(at), f32::from(y), f32::from(end - at), 1.)
            });
        let bounds = match offer {
            Some(bounds) => bounds,
            None => {
                grid.regions()
                    .iter()
                    .find(|r| r.label.as_deref() == Some(label))?
                    .bounds
            }
        };
        // The foot's rows stand lower, in the pixels under the grid, as Desktop finds them.
        let row = (bounds.y / cellix_render::UNIT).clamp(0, i32::from(grid.height()) - 1);
        let (_, drop) =
            crate::grid_paint::stand(grid.height(), grid.foot, layout.under, row as u16);
        Some((bounds, drop))
    }) else {
        return;
    };
    let unit = cellix_render::UNIT as f32;
    let x = (r.x as f32 + r.w as f32 / 2.0) / unit * layout.cell.width as f32;
    let y = (r.y as f32 + r.h as f32 / 2.0) / unit * layout.cell.row as f32 + drop as f32;
    let at = layout.origin + egui::vec2(x, y) / layout.scale;
    raw.events.push(egui::Event::PointerMoved(at));
    // eframe's own capture comes on the second pass, before the grid has been laid out and
    // the pointer put on it: the scene takes its picture once the pointer has rested a while,
    // with the server's echo of it in, as the browser scenes take theirs.
    static RESTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rested = RESTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if rested == 30 {
        capture(ctx, "Pointer");
    }
    ctx.request_repaint();
}

/// Opens the project's page from All projects, then its Research view, and waits for the
/// paper's figure to be drawn as a picture, with its caption: the scene fails rather than
/// picture the figures' captions alone.
fn research_figures(ctx: &Context, client: &mut Terminal) {
    use cellix_render::Paint;
    use cellix_wire::{ClientMsg, Input, Mods, MouseKind};
    let wait = |client: &mut Terminal, what: &str, done: &dyn Fn(&cellix_render::Grid) -> bool| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            client.tick(ctx);
            let grid = client.visual_view().and_then(|v| v.grid());
            if grid.is_some_and(done) {
                return;
            }
            assert!(
                std::time::Instant::now() < until,
                "{what} never showed: {:?}",
                grid.map(|g| g.text())
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    // The row of views, Brief to Research, and Research's place on it.
    let views = |grid: &cellix_render::Grid| {
        (0..grid.height()).find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("Research")?;
            row.contains("Brief")
                .then(|| (row[..at].chars().count() as f32 + 2.0, f32::from(y) + 0.5))
        })
    };
    let press = |client: &mut Terminal, (x, y): (f32, f32)| {
        let view = client.visual_view().unwrap();
        for kind in [MouseKind::Left, MouseKind::Up] {
            assert!(view.send(&ClientMsg::Input(Input::Mouse {
                steps: 1,
                kind,
                x,
                y,
                mods: Mods::default(),
            })));
        }
    };
    // Compass opens on All projects: the project's row, under WHERE EACH ONE IS, opens its
    // page, which has the views.
    let project = |grid: &cellix_render::Grid| {
        let heading =
            (0..grid.height()).find(|&y| grid.row_text(y).contains("WHERE EACH ONE IS"))?;
        (heading + 2..grid.height()).find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("orchard")?;
            Some((row[..at].chars().count() as f32 + 2.0, f32::from(y) + 0.5))
        })
    };
    wait(client, "Compass", &|grid| {
        views(grid).is_some() || project(grid).is_some()
    });
    let grid = client.visual_view().and_then(|v| v.grid()).unwrap();
    if views(grid).is_none() {
        let at = project(grid).unwrap();
        press(client, at);
    }
    wait(client, "Compass's views", &|grid| views(grid).is_some());
    let grid = client.visual_view().and_then(|v| v.grid()).unwrap();
    let at = views(grid).unwrap();
    press(client, at);
    wait(client, "the Research view", &|grid| {
        grid.text().contains("Scoreboard")
    });
    // The figures come after the scoreboard, the suggestions and the table: the page is
    // scrolled to its end, until a wheel moves the caption no more, so the picture shows
    // what's at its foot, the figure over its caption. Where the page fits, that's at once.
    let caption = |grid: &cellix_render::Grid| {
        (0..grid.height()).find(|&y| grid.row_text(y).contains("Loss falls with depth"))
    };
    let mut before = None;
    for _ in 0..40 {
        let grid = client.visual_view().and_then(|v| v.grid()).unwrap();
        let (height, width) = (grid.height(), grid.width());
        let now = caption(grid);
        let layout = client.visual_view().and_then(|v| v.layout());
        eprintln!(
            "compass-research: {width}x{height} cells, the caption on row {now:?}, the view's \
             layout {layout:?}"
        );
        if now.is_some() && now == before {
            break;
        }
        before = now;
        let view = client.visual_view().unwrap();
        assert!(view.send(&ClientMsg::Input(Input::Mouse {
            steps: 3,
            kind: MouseKind::ScrollDown,
            x: f32::from(width) * 0.6,
            y: f32::from(height) * 0.6,
            mods: Mods::default(),
        })));
        let until = std::time::Instant::now() + std::time::Duration::from_millis(400);
        while std::time::Instant::now() < until {
            client.tick(ctx);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    wait(client, "the figure at the page's foot", &|grid| {
        caption(grid).is_some() && grid.paint.iter().any(|p| matches!(p, Paint::Image { .. }))
    });
    settle(ctx, client);
}

/// Lays the window out as its first frame does, in a scratch context, until the first tab's
/// grid is the size its view asks for: for a scene whose steps run before that frame.
fn lay_out_window(ctx: &Context, app: &mut Desktop) {
    let scratch = Context::default();
    style::install(&scratch);
    app.appearance(&scratch);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let mut output = scratch.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024., 640.),
                )),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        output.textures_delta.clear();
        let client = &mut app.tabs[0].client;
        client.tick(ctx);
        let view = client.visual_view().unwrap();
        let fits = (view.layout()).is_some_and(|layout| {
            view.grid()
                .is_some_and(|g| (g.width(), g.height()) == (layout.cols, layout.rows))
        });
        if fits {
            return;
        }
        assert!(
            std::time::Instant::now() < until,
            "the window's view never had its size: {:?}",
            view.layout()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Opens a terminal in the side pane and gives the pane the whole window.
fn maximize_pane(ctx: &Context, client: &mut Terminal) {
    use cellix_wire::{ClientMsg, WireCommand};
    for command in ["View: Toggle Terminal", "View: Toggle Maximized Side Pane"] {
        let view = client.visual_view().expect("direct connection");
        assert!(view.send(&ClientMsg::Command(WireCommand::Run(command.into()))));
        settle(ctx, client);
    }
}

/// Drags the sidebar's edge to `columns`, as a person does, and waits for the header to draw.
fn drag_sidebar(ctx: &Context, client: &mut Terminal, columns: f32) {
    use cellix_render::RegionKind;
    use cellix_wire::{ClientMsg, Input, Mods, MouseKind};
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let edge = loop {
        client.tick(ctx);
        let found = client
            .visual_view()
            .and_then(|v| v.grid())
            .and_then(|grid| {
                grid.regions()
                    .iter()
                    .filter(|r| r.kind == RegionKind::Sash { across: false })
                    .min_by_key(|r| r.bounds.x)
                    .map(|r| r.bounds)
            });
        if let Some(edge) = found {
            break edge;
        }
        assert!(std::time::Instant::now() < until, "no sidebar edge");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let unit = cellix_render::UNIT as f32;
    let x = (edge.x as f32 + edge.w as f32 / 2.0) / unit;
    let y = (edge.y as f32 + edge.h as f32 / 2.0) / unit;
    let view = client.visual_view().unwrap();
    for (kind, x) in [
        (MouseKind::Left, x),
        (MouseKind::Drag, (x + columns) / 2.0),
        (MouseKind::Drag, columns),
        (MouseKind::Up, columns),
    ] {
        assert!(view.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: Mods::default(),
        })));
    }
    settle(ctx, client);
}
