//! Drive the same setup and dashboard presses in a local and an SSH Desktop view.
use super::*;
use crate::bootstrap::{TEST_SSH_PATH, tests::executable};
use cellix_wire::{ClientMsg, Input, MouseKind, WireCommand};
use std::fs;
use std::time::Instant;

fn press(t: &mut Terminal, ctx: &Context, word: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        t.tick(ctx);
        let view = t.view.as_mut().unwrap();
        let grid = view.grid().unwrap();
        let location = grid.paint.iter().find_map(|p| {
            let cellix_render::Paint::Text { x, y, text, .. } = p else {
                return None;
            };
            let unit = cellix_render::UNIT as f32;
            (text == word).then_some((*x as f32 / unit + 0.2, *y as f32 / unit + 0.5))
        });
        if let Some((x, y)) = location {
            for kind in [MouseKind::Left, MouseKind::Up] {
                assert!(view.send(&ClientMsg::Input(Input::Mouse {
                    kind,
                    x,
                    y,
                    steps: 1,
                    mods: Default::default()
                })));
            }
            return;
        }
        assert!(Instant::now() < end, "missing {word} in {}", grid.text());
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_starts_the_approved_project_lead_in_local_and_ssh_workspaces() {
    for (ssh, agent) in [(false, "claude"), (true, "codex")] {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let home = dir.path().canonicalize().unwrap();
        let root = home.join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("README.md"), "Orchard").unwrap();
        let cli = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/debug/cellix")
            .canonicalize()
            .unwrap();
        std::os::unix::fs::symlink(cli, home.join("program")).unwrap();
        executable(
            &home,
            agent,
            include_str!("../../../crates/cellix/tests/fixtures/lead.sh"),
        );
        executable(
            &home,
            "cellix",
            r#"
home="$(dirname "$0")"
exec env -i HOME="$home" PATH="$home:/usr/bin:/bin" XDG_CACHE_HOME="$home/cache" SHELL=/bin/sh CELLIX_SHELL_PATH=read "$home/program" "$@""#,
        );
        // Its server is stopped as the person stops one, once the test is done or failed:
        // Cellix ends nothing by itself, and a server stays a moment after its folder goes.
        struct Stop(std::path::PathBuf, std::path::PathBuf);
        impl Drop for Stop {
            fn drop(&mut self) {
                let _ = std::process::Command::new(&self.0)
                    .args(["server", "stop"])
                    .arg(&self.1)
                    .arg("--yes")
                    .stdin(std::process::Stdio::null())
                    .output();
            }
        }
        let _stop = Stop(home.join("cellix"), root.clone());
        let profile = if ssh {
            executable(
                &home,
                "ssh",
                r#"
export HOME="$(dirname "$0")"
cd "$HOME" || exit 1
for remote do :; done
exec /bin/sh -c "$remote""#,
            );
            TEST_SSH_PATH.with(|p| {
                *p.borrow_mut() = Some(
                    std::env::join_paths([
                        home.as_path(),
                        std::path::Path::new("/usr/bin"),
                        std::path::Path::new("/bin"),
                    ])
                    .unwrap(),
                )
            });
            Profile::Ssh {
                alias: "fixture".into(),
                keepalive: 5,
                directory: "~/project".into(),
                theme: "dark".into(),
            }
        } else {
            Profile::Local {
                executable: home.join("cellix"),
                directory: root,
                theme: "dark".into(),
            }
        };
        let ctx = Context::default();
        let mut t = Terminal::workspace(profile, None, true);
        super::reconnect::wait(&mut t, &ctx, "");
        let view = t.view.as_mut().unwrap();
        assert!(view.send(&ClientMsg::Resize(cellix_wire::Display {
            cols: 152,
            rows: 62,
            cell: Some((18, 38)),
            scale: 2.,
            tier: cellix_wire::Tier::Desktop,
            ..Default::default()
        })));
        assert!(view.send(&ClientMsg::Command(WireCommand::Run(
            "Harness: Set up project".into()
        ))));
        assert!(view.send(&ClientMsg::Input(Input::Text("Test the app".into()))));
        press(&mut t, &ctx, "Next");
        press(&mut t, &ctx, if ssh { "Codex" } else { "Claude Code" });
        press(&mut t, &ctx, "Single lead");
        press(&mut t, &ctx, "Next");
        if ssh {
            press(&mut t, &ctx, "Start the lead");
        }
        press(&mut t, &ctx, "Approve");
        if ssh {
            press(&mut t, &ctx, "Manage harness");
            press(&mut t, &ctx, "Start the lead");
        }
        let end = Instant::now() + Duration::from_secs(15);
        while !home.join("ready").exists() {
            t.tick(&ctx);
            assert!(
                Instant::now() < end,
                "{}",
                t.view.as_ref().unwrap().grid().unwrap().text()
            );
            thread::sleep(Duration::from_millis(15));
        }
        assert!(
            fs::read_to_string(home.join("leads"))
                .unwrap()
                .starts_with(&format!("{agent} harness-lead-"))
        );
        fs::write(home.join("done"), "").unwrap();
        t.view
            .as_mut()
            .unwrap()
            .send(&ClientMsg::Command(WireCommand::Detach));
        t.disconnect();
        drop(t);
        // Cellix ends nothing by itself, so the test ends what it started before its home goes:
        // the folder's server, and the leads in it. Removed while that server still wrote to
        // its cache, the home stayed with `done` gone, and a lead waited for it for good, its
        // server with it (seen under a full run's load: only `cache` was left).
        let stopped = std::process::Command::new(home.join("cellix"))
            .args(["server", "stop", "--yes"])
            .arg(home.join("project"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        // Stopped, or none ran by then: nothing serves the folder either way.
        assert!(matches!(stopped.status.code(), Some(0 | 3)), "{stopped:?}");
        let end = Instant::now() + Duration::from_secs(30);
        while let Some(left) = running_from(&home) {
            assert!(
                Instant::now() < end,
                "still running from the test's home:\n{left}"
            );
            thread::sleep(Duration::from_millis(50));
        }
        TEST_SSH_PATH.with(|p| *p.borrow_mut() = None);
        drop(dir);
        assert!(!home.exists(), "the test's home outlived it");
    }
}

/// What still runs from `home`, as `ps` lists it, or None.
fn running_from(home: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .ok()?;
    let home = home.display().to_string();
    let left: Vec<&str> = std::str::from_utf8(&out.stdout)
        .ok()?
        .lines()
        .filter(|line| line.contains(&home))
        .collect();
    (!left.is_empty()).then(|| left.join("\n"))
}
