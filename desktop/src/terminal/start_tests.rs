//! A workspace whose server takes a moment to start, as Desktop shows it (#116).
use super::*;
use std::path::Path;
use std::time::Instant;

/// A server slowed past the 5 s a client once gave it: Desktop's connecting pane says the
/// workspace's server is starting, and the workspace opens once it answers, never failing.
#[test]
fn a_slow_server_start_says_the_workspace_server_is_starting_and_opens() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("rows.txt"), "plant the rows\n").unwrap();
    let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let mut term = Terminal::pending(
        Profile::Local {
            executable,
            directory: folder.clone(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        false,
    ));
    term.recovery.wire = true;
    let Some(Action::Launch {
        generation,
        mut command,
    }) = term.recovery.connect()
    else {
        panic!("no command")
    };
    command
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .env("CELLIX_APART", "session")
        .env("CELLIX_SERVE_DELAY_FOR_TEST", "7000");
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let ctx = Context::default();
    let entry = crate::Bookmark {
        name: "Orchard".into(),
        directory: folder.display().to_string(),
        ..Default::default()
    };
    let began = Instant::now();
    let pane = |term: &Terminal| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900., 600.))),
                ..Default::default()
            },
            |ui| {
                crate::workspace::connecting(ui, term, &entry, "this Mac");
            },
        );
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut said = false;
    while !term.live() {
        term.tick(&ctx);
        if term.server_starting() {
            let words = pane(&term);
            assert!(words.contains("Starting the workspace server…"), "{words}");
            said = true;
        }
        assert!(
            term.connection_state().couldnt_connect().is_none()
                && began.elapsed() < Duration::from_secs(60),
            "the slow start failed: {:?} {}",
            term.connection_state(),
            term.diagnostics()
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert!(said, "the pane said the server was starting");
    assert!(
        began.elapsed() >= Duration::from_secs(7),
        "the start was slowed"
    );
    term.disconnect();
}
