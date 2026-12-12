//! Opt-in guarded native screenshots with isolated settings and no network.
use super::*;

pub(super) fn scene(ctx: &Context, scene: &str) -> std::io::Result<Desktop> {
    let dir = tempfile::Builder::new()
        .prefix("visual-")
        .tempdir_in("target")?
        .keep()
        .canonicalize()?;
    let mut app = Desktop::load(dir.join("desktop.json"), ctx)?;
    app.library.theme = if scene == "settings" {
        Theme::Light
    } else {
        Theme::Dark
    };
    app.appearance(ctx);
    app.library.spaces.push("Development".into());
    let entry = Bookmark {
        name: "Desktop".into(),
        space: "Development".into(),
        directory: dir.display().to_string(),
        kind: Kind::Local,
        host: String::new(),
    };
    app.library.bookmarks.push(entry.clone());
    match scene {
        "launcher" => {}
        "settings" => app.page = Page::Settings,
        "profile" => app.edit(Kind::Ssh, None),
        "cellix" | "shell" => {
            let profile = if scene == "cellix" {
                std::fs::write(dir.join("example.rs"), "fn main() {}\n")?;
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
            app.tabs.push(Tab {
                entry,
                client,
                in_shell: false,
                shell: None,
                disconnected: false,
            });
            app.select(0);
        }
        _ => return Err(std::io::ErrorKind::InvalidInput.into()),
    }
    Ok(app)
}
