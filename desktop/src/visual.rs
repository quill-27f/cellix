//! Opt-in guarded native screenshots with isolated settings and no network.
use super::*;

pub(super) fn scene(ctx: &Context, scene: &str) -> std::io::Result<Desktop> {
    let dir = tempfile::Builder::new()
        .prefix("visual-")
        .tempdir()?
        .keep()
        .canonicalize()?
        .join("orchard");
    std::fs::create_dir(&dir)?;
    let mut app = Desktop::load(dir.join("desktop.json"), ctx)?;
    app.library.theme = if scene == "settings" {
        Theme::Light
    } else {
        Theme::Dark
    };
    app.appearance(ctx);
    app.library.spaces.push("Development".into());
    let entry = Bookmark {
        name: "Orchard".into(),
        space: "Development".into(),
        directory: dir.display().to_string(),
        kind: Kind::Local,
        host: String::new(),
        keepalive: None,
    };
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
    match scene {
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
        "search" => app.page = Page::Search,
        "settings" => app.page = Page::Settings,
        "profile" => {
            app.edit(Kind::Ssh, None);
            app.draft.name = "Orchard staging".into();
            app.draft.host = "staging.example.org".into();
            app.draft.directory = "/srv/orchard".into();
        }
        "agents" | "pair" | "cellix" | "shell" | "compass" | "split" | "focus" | "dock" => {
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
            let profile = if scene != "shell" {
                Profile::Local {
                    executable: std::env::current_dir()?.join("target/debug/cellix"),
                    directory: dir.clone(),
                    theme: "dark".into(),
                }
            } else {
                Profile::Shell {
                    executable: "/bin/sh".into(),
                    directory: dir.clone(),
                }
            };
            let mut client = Terminal::new(profile, None);
            for _ in 0..50 {
                client.tick(ctx);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if scene != "shell" {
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
            if matches!(scene, "agents" | "pair") {
                for _ in 0..if scene == "agents" { 2 } else { 1 } {
                    client.send(b"\x1b[108;7u".to_vec());
                }
            }
            if scene == "shell" {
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
            match scene {
                "compass" => app.page = Page::Compass,
                "focus" => app.focus = true,
                "dock" | "split" => {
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
                    if scene == "dock" {
                        app.tabs[0].in_shell = true;
                        app.tabs[0].shell_focus = true;
                        app.tabs[0].shell = Some(shell);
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
                        app.toggle_split();
                    }
                }
                _ => {}
            }
        }
        _ => return Err(std::io::ErrorKind::InvalidInput.into()),
    }
    Ok(app)
}

fn settle(ctx: &Context, term: &mut Terminal) {
    for _ in 0..50 {
        term.tick(ctx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
