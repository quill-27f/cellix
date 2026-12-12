use super::*;
use egui::{Event, RawInput, Rect, Shape, pos2, vec2};

fn headless(ctx: &Context, input: RawInput, draw: impl FnMut(&mut Ui)) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, draw);
    // Inspect paint shapes without uploading the glyph atlas to a GPU.
    output.textures_delta.clear();
    output
}

fn frame(app: &mut Desktop, ctx: &Context, key: Option<(Modifiers, Key)>) -> String {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
        ..Default::default()
    };
    if let Some((modifiers, key)) = key {
        input.events.push(Event::ModifiersChanged(modifiers));
        input.events.push(Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        });
    }
    let output = headless(ctx, input, |ui| app.draw(ui));
    output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn desktop_shortcuts_drive_launcher_settings_and_workspaces() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.library.spaces.push("Research".into());
    let desktop = if ctx.os().is_mac() {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL | Modifiers::SHIFT
    };
    let text = frame(&mut app, &ctx, None);
    assert!(
        text.contains("Local folder") && text.contains("SSH connection"),
        "{text}"
    );
    for name in ["Personal", "Research"] {
        app.open(
            Bookmark {
                name: name.into(),
                space: name.into(),
                kind: Kind::Ssh,
                host: name.to_lowercase(),
                directory: "~".into(),
                ..Default::default()
            },
            Some("invalid".into()),
        );
    }
    app.select(0);
    let sidebar = frame(&mut app, &ctx, None);
    assert!(
        sidebar.contains("New machine")
            && sidebar.contains("Research")
            && !sidebar.contains("New space"),
        "{sidebar}"
    );
    assert!(frame(&mut app, &ctx, Some((desktop, Key::Num2))).contains("Research"));
    assert_eq!(app.space, "Research");
    assert!(frame(&mut app, &ctx, Some((desktop, Key::K))).contains("Switch workspace"));
    frame(&mut app, &ctx, Some((Modifiers::NONE, Key::Escape)));
    assert!(frame(&mut app, &ctx, Some((desktop, Key::Comma))).contains("Appearance"));
}

#[test]
fn remote_shell_never_interpolates_folder_as_code() {
    let mut b = Bookmark {
        kind: Kind::Ssh,
        host: "lab".into(),
        keepalive: None,
        space: "Work".into(),
        name: "SSH".into(),
        directory: "~/O'Neil $(false)".into(),
    };
    b.validate().unwrap();
    let Some(Profile::Custom { executable, args }) = workspace_shell(&b) else {
        panic!()
    };
    assert_eq!(executable, PathBuf::from("ssh"));
    assert_eq!(args[1], "lab");
    assert!(args[2].contains(r#""$HOME"/'O'\''Neil $(false)'"#));
    assert!(matches!(profile(&b,Theme::Light),Profile::Ssh{theme,..} if theme=="light"));
}

#[test]
fn restore_skips_ordinary_shells_custom_commands_and_unverified_projects() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.json");
    let mut state = Library::load(&path).unwrap();
    state.restore = true;
    for kind in [Kind::Custom, Kind::Shell, Kind::Local, Kind::Ssh] {
        let b = Bookmark {
            kind,
            name: "Test".into(),
            space: "Work".into(),
            directory: dir.path().display().to_string(),
            host: "lab".into(),
            keepalive: None,
        };
        state.tabs.push((b, None));
    }
    state.save(&path).unwrap();
    let app = Desktop::load(path, &Context::default()).unwrap();
    assert!(app.tabs.is_empty());
}

/// Exercise the existing CLI without requiring the integration branch's --desktop mode.
#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn current_cli_paints_file_contents_through_the_terminal_widget() {
    let cli = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .expect("Build the repository CLI first");
    let dir = tempfile::tempdir().unwrap();
    let marker = "CELLIXEMBEDMARKER";
    std::fs::write(dir.path().join("sample.txt"), format!("{marker}\n")).unwrap();
    let profile = Profile::Custom {
        executable: "/usr/bin/env".into(),
        args: vec![
            "-i".into(),
            "PATH=/usr/bin:/bin".into(),
            "TERM=xterm-256color".into(),
            "COLORTERM=truecolor".into(),
            "CELLIX_NO_BROKER=1".into(),
            format!("HOME={}", dir.path().display()),
            "/bin/sh".into(),
            "-c".into(),
            r#"cd "$HOME" && exec "$1" sample.txt"#.into(),
            "smoke".into(),
            cli.display().to_string(),
        ],
    };
    let ctx = Context::default();
    let mut term = Terminal::new(profile, None);
    let mut text = String::new();
    for _ in 0..200 {
        term.tick(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1280., 760.))),
            ..Default::default()
        };
        let output = headless(&ctx, input, |ui| {
            egui::CentralPanel::default()
                .show(ui, |ui| term.show(ui, 14.))
                .inner
        });
        text = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        if text.contains(marker) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    term.disconnect();
    assert!(
        text.contains(marker),
        "Missing file contents in widget paint output: {text}"
    );
}

#[test]
fn terminal_preserves_interrupt_and_word_erase() {
    let ctx = Context::default();
    let mut raw = RawInput::default();
    for (key, modifiers) in [
        (Key::C, Modifiers::CTRL),
        (Key::W, Modifiers::CTRL),
        (Key::C, Modifiers::CTRL | Modifiers::SHIFT),
    ] {
        raw.events.push(Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        });
    }
    route_clipboard(&ctx, &mut raw, true);
    assert!(matches!(
        raw.events[..],
        [
            Event::Key { key: Key::C, .. },
            Event::Key { key: Key::W, .. },
            Event::Copy
        ]
    ));
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let _ = headless(&ctx, raw, |ui| {
        app.shortcuts(ui.ctx());
        assert!(ui.input(|i| i.key_pressed(Key::W) && i.key_pressed(Key::C)));
    });
}

#[test]
fn system_appearance_changes_live_and_manual_choice_wins() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let _ = headless(
            &ctx,
            RawInput {
                system_theme: Some(theme),
                ..Default::default()
            },
            |ui| {
                assert_eq!(ui.visuals().dark_mode, theme == egui::Theme::Dark);
            },
        );
    }
    app.library.theme = Theme::Light;
    app.appearance(&ctx);
    let _ = headless(
        &ctx,
        RawInput {
            system_theme: Some(egui::Theme::Dark),
            ..Default::default()
        },
        |ui| assert!(!ui.visuals().dark_mode),
    );
}

#[cfg(unix)]
#[test]
fn ordinary_shell_accepts_keyboard_input_and_paints_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let mut term = Terminal::new(
        Profile::Shell {
            executable: "/bin/sh".into(),
            directory: dir.path().to_owned(),
        },
        None,
    );
    let ctx = Context::default();
    let mut painted = String::new();
    for frame in 0..120 {
        term.tick(&ctx);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(800., 500.))),
            ..Default::default()
        };
        if frame == 3 {
            // The marker must appear in command output, never in the echoed input.
            input
                .events
                .push(Event::Text("printf 'READY%s\\n' 42".into()));
            input.events.push(Event::Key {
                key: Key::Enter,
                modifiers: Modifiers::NONE,
                physical_key: None,
                pressed: true,
                repeat: false,
            });
        }
        let output = headless(&ctx, input, |ui| term.show(ui, 14.));
        painted = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        if painted.contains("READY42") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    term.disconnect();
    assert!(
        painted.contains("READY42"),
        "Shell did not print the expected result"
    );
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn embedded_client_stays_in_its_workspace_through_resize() {
    let dir = tempfile::tempdir().unwrap();
    let bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    std::fs::write(dir.path().join("local-proof.txt"), "hello").unwrap();
    let ctx = Context::default();
    // Exercise the universal cell fallback independently of the graphics test.
    let mut term = Terminal::with_pixels(
        Profile::Local {
            executable: bin,
            directory: dir.path().to_owned(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    for width in [1150., 740., 1100.] {
        let mut text = String::new();
        for _ in 0..150 {
            term.tick(&ctx);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 610.))),
                ..Default::default()
            };
            let output = headless(&ctx, input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| term.show(ui, 14.));
            });
            text = output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
            if term.live() && text.contains("local-proof.txt") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            term.live() && text.contains("local-proof.txt"),
            "width {width}, {} · {text}",
            term.diagnostics()
        );
        assert!(!text.contains("OpenFolder"));
    }
    term.disconnect();
    assert!(!term.live());
}

#[test]
fn desktop_update_controls_preserve_the_opt_out_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("profiles.json");
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    assert!(!app.library.disable_updates);
    app.page = Page::Settings;
    let settings = frame(&mut app, &ctx, None);
    assert!(settings.contains("Check and install"), "{settings}");
    app.library.disable_updates = true;
    app.save_changes();
    let restarted = Desktop::load(path, &ctx).unwrap();
    assert!(restarted.library.disable_updates);
    assert!(!restarted.updates.busy());
}

#[test]
fn linux_connectors_pass_one_command_and_never_type_into_an_interactive_prompt() {
    let executable = std::env::current_exe().unwrap();
    let mut guest = Bookmark {
        name: "Guest".into(),
        space: "Work".into(),
        kind: Kind::Vitrine,
        host: "Fedora Dev".into(),
        keepalive: None,
        directory: "~/Program files".into(),
    };
    guest.validate().unwrap();
    let mut session = recovery::Recovery::new(profile(&guest, Theme::Auto), None);
    let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
        panic!()
    };
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args[0], "ssh");
    assert_eq!(args[1], "Fedora Dev");
    assert_eq!(args[2], "-tt");
    let script = args.last().unwrap().to_str().unwrap();
    assert!(script.contains("checksums.txt"));
    assert!(script.ends_with(r#"'--desktop' 'auto' "$HOME"/'Program files'"#));
    assert!(session.allows_authentication() && !session.input_enabled());
    guest.host = "--mac-keys".into();
    assert!(guest.validate().is_err());

    guest.kind = Kind::RemoteCommand;
    guest.host = executable.display().to_string();
    guest.validate().unwrap();
    let mut session = recovery::Recovery::new(profile(&guest, Theme::Auto), None);
    let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
        panic!()
    };
    assert_eq!(command.get_program(), executable);
    assert_eq!(command.get_args().collect::<Vec<_>>(), [script]);
    assert!(session.allows_authentication() && !session.input_enabled());
    session.terminated(session.generation(), 255);
    assert_eq!(
        session.state(),
        recovery::State::Blocked(recovery::Failure::Unverified)
    );
    guest.kind = Kind::Custom;
    guest.validate().unwrap();
    assert!(guest.directory.is_empty());
    let mut session = recovery::Recovery::new(profile(&guest, Theme::Auto), None);
    let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
        panic!()
    };
    assert_eq!(command.get_args().count(), 0);
    assert_eq!(session.state(), recovery::State::Manual);
}

#[test]
fn desktop_ssh_keepalive_survives_reload_and_reaches_the_transport() {
    let mut entry: Bookmark = serde_json::from_str(
        r#"{"kind":"Ssh","name":"Server","host":"lab","directory":"~","space":"Work"}"#,
    )
    .unwrap();
    assert_eq!(entry.keepalive, None);
    for (selected, expected) in [(None, 15), (Some(28), 28), (Some(0), 5), (Some(250), 60)] {
        entry.keepalive = selected;
        let saved = serde_json::to_string(&entry).unwrap();
        let reloaded: Bookmark = serde_json::from_str(&saved).unwrap();
        let option = format!("ServerAliveInterval={expected}");
        let mut session = recovery::Recovery::new(profile(&reloaded, Theme::Auto), None);
        let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
            panic!()
        };
        assert!(
            command
                .get_args()
                .any(|arg| arg.to_str() == Some(option.as_str()))
        );
        if selected.is_some() {
            let Some(Profile::Custom { args, .. }) = workspace_shell(&reloaded) else {
                panic!()
            };
            assert!(args.contains(&option));
        }
    }
}

#[test]
fn application_mark_has_a_transparent_surround_and_opaque_center() {
    let icon = app_icon();
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba[3], 0);
    assert_eq!(icon.rgba[4 * (128 * 256 + 128) + 3], 255);
}
