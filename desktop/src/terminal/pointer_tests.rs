//! The pointer over a directly drawn workspace and Ctrl+click in it, with the real CLI: the
//! shape the shared components ask for is the one Desktop shows, and Ctrl+click and Cmd+click
//! open what an agent's output names, as Ctrl+click does in the terminal (#118).
use super::*;
use egui::{CursorIcon, FullOutput, Pos2};
use std::path::Path;
use std::time::Instant;

pub(super) const SCREEN: egui::Vec2 = egui::vec2(1230., 720.);

pub(super) struct Workspace {
    pub(super) term: Terminal,
    pub(super) ctx: Context,
    pub(super) pointer: Option<Pos2>,
    /// Last, so it's dropped after the window is.
    pub(super) _stop: Option<StopWhatRuns>,
}

/// Stops what a test's workspace left running once dropped, the test done or failed, as the
/// person does: `cellix server stop` with the test's own environment, then any session still
/// held in its cache, by the program its host names. Cellix ends no session by itself, so the
/// Terminal's stand-in, which sleeps, would run on after the test.
pub(super) struct StopWhatRuns {
    home: std::path::PathBuf,
    folder: std::path::PathBuf,
}

impl Drop for StopWhatRuns {
    fn drop(&mut self) {
        let executable = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/cellix");
        let _ = Command::new(executable)
            .args(["server", "stop"])
            .arg(&self.folder)
            .arg("--yes")
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .env("XDG_CACHE_HOME", &self.home)
            .env("CELLIX_APART", "session")
            .stdin(std::process::Stdio::null())
            .output();
        // A host keeps its program's pid beside its socket while it runs, and ends with it.
        let mut held = Vec::new();
        for folder in std::fs::read_dir(self.home.join("cellix/sessions"))
            .into_iter()
            .flatten()
            .flatten()
        {
            for file in std::fs::read_dir(folder.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = file.path();
                if path.extension().is_some_and(|e| e == "pid")
                    && let Ok(pid) = std::fs::read_to_string(&path)
                    && let Ok(pid) = pid.trim().parse::<i32>()
                {
                    // The program a host of this test's own cache runs. Desktop has libc only
                    // on macOS, and these tests build on Linux too.
                    let _ = Command::new("kill")
                        .args(["-KILL", &pid.to_string()])
                        .status();
                    held.push(path.with_extension("sock"));
                }
            }
        }
        let until = Instant::now() + Duration::from_secs(10);
        while held.iter().any(|socket| socket.exists()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// A workspace on `folder` drawn directly, as Desktop opens one, with `shell` as its Terminal:
/// on this computer, or on another over SSH, where the far machine is the real CLI with an SSH
/// server's variable set and the link is compressed as SSH's is.
pub(super) fn workspace(home: &Path, folder: &Path, shell: &Path, remote: bool) -> Workspace {
    let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let profile = if remote {
        Profile::Ssh {
            alias: "far".into(),
            keepalive: 15,
            directory: folder.display().to_string(),
            theme: "dark".into(),
        }
    } else {
        Profile::Local {
            executable: executable.clone(),
            directory: folder.to_owned(),
            theme: "dark".into(),
        }
    };
    let mut term = Terminal::pending(profile, None, !remote);
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        remote,
    ));
    term.recovery.wire = true;
    let Some(Action::Launch {
        generation,
        mut command,
    }) = term.recovery.connect()
    else {
        panic!("no command")
    };
    if remote {
        command = Command::new(&executable);
        command
            .args(["attach", "--stdio", "--theme", "dark"])
            .arg(folder)
            .current_dir(home)
            .env("SSH_CONNECTION", "192.0.2.10 50000 192.0.2.20 22");
    }
    command
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home)
        .env("SHELL", shell)
        .env("CELLIX_APART", "session");
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    Workspace {
        term,
        ctx: Context::default(),
        pointer: None,
        _stop: Some(StopWhatRuns {
            home: home.to_owned(),
            folder: folder.to_owned(),
        }),
    }
}

impl Workspace {
    /// One frame of Desktop's, with `events`.
    pub(super) fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.term.tick(&self.ctx);
        let mut out = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
                events,
                ..Default::default()
            },
            |ui| self.term.show(ui, 14.),
        );
        out.textures_delta.clear();
        out
    }

    pub(super) fn text(&self) -> String {
        let view = self.term.view.as_ref().unwrap();
        view.grid().map(|g| g.text()).unwrap_or_default()
    }

    /// Frames until the grid fills the pane and `done` holds for its text.
    pub(super) fn until(&mut self, what: &str, done: impl Fn(&str) -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            self.frame(Vec::new());
            let view = self.term.view.as_ref().unwrap();
            let fits = view.layout().is_some_and(|l| {
                view.grid()
                    .is_some_and(|g| (g.width(), g.height()) == (l.cols, l.rows))
            });
            if self.term.live() && fits && done(&self.text()) {
                return;
            }
            assert!(
                Instant::now() < until,
                "never {what}: {}\n{}",
                self.term.diagnostics(),
                self.text()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The middle of the cell `along` characters into `word`, on the first row whose text has
    /// `row` and then `word`, in points.
    pub(super) fn at(&self, row: &str, word: &str, along: usize) -> Pos2 {
        let view = self.term.view.as_ref().unwrap();
        let grid = view.grid().unwrap();
        let layout = view.layout().unwrap();
        let (y, column) = (0..grid.height())
            .find_map(|y| {
                let text = grid.row_text(y);
                let start = text.find(row)?;
                let at = start + text[start..].find(word)?;
                Some((y, text[..at].chars().count() + along))
            })
            .unwrap_or_else(|| panic!("no {word} after {row} in\n{}", grid.text()));
        let x = layout.origin.x + (column as f32 + 0.5) * layout.cell.width as f32 / layout.scale;
        // Rows can stand apart at the foot, so find this one's points from where they land.
        let tops: Vec<f32> = (0..(SCREEN.y * 4.) as usize)
            .map(|q| layout.origin.y + q as f32 / 4.)
            .filter(|&py| {
                view.place(egui::pos2(x, py))
                    .is_some_and(|(_, r)| r as u16 == y)
            })
            .collect();
        let (first, last) = (tops.first().unwrap(), tops.last().unwrap());
        egui::pos2(x, (first + last) / 2.)
    }

    /// Moves the pointer to `to` with `modifiers` held, and frames until Desktop's pointer is
    /// `want`, as the server asks for it.
    pub(super) fn hover(&mut self, to: Pos2, modifiers: Modifiers, want: CursorIcon, what: &str) {
        let mut events = vec![Event::ModifiersChanged(modifiers)];
        if self.pointer != Some(to) {
            events.push(Event::PointerMoved(to));
        }
        self.pointer = Some(to);
        let until = Instant::now() + Duration::from_secs(10);
        let mut seen = self.frame(events).platform_output.cursor_icon;
        while seen != want {
            assert!(
                Instant::now() < until,
                "{what}: the pointer stayed {seen:?}, not {want:?}"
            );
            thread::sleep(Duration::from_millis(10));
            seen = self.frame(Vec::new()).platform_output.cursor_icon;
        }
    }

    /// A press and release of `button` at `at` with `modifiers` held.
    pub(super) fn click(&mut self, at: Pos2, button: PointerButton, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(at),
                Event::PointerButton {
                    pos: at,
                    button,
                    pressed,
                    modifiers,
                },
            ]);
        }
        self.pointer = Some(at);
    }
}

fn shell(dir: &Path) -> std::path::PathBuf {
    let script = "#!/bin/sh\n\
        echo '● Write(docs/plan.txt)'\n\
        echo '  ⎿  Wrote 2 lines to report.txt'\n\
        echo 'see https://example.com/term/a'\n\
        echo shell-ready\n\
        exec sleep 600\n";
    let path = dir.join("stand-in-shell");
    std::fs::write(&path, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The pointer is the hand over a file row, the I-beam over a file's text and the arrow where
/// nothing is pressed; with Ctrl or Cmd held over a path an agent printed or a link, the hand.
/// Ctrl+click and Cmd+click there open the file, as Ctrl+click does in the terminal, and a
/// right press still gives the menu.
#[test]
fn the_pointer_follows_cellix_and_ctrl_or_cmd_click_opens_an_agents_file() {
    pointer_and_ctrl_click(false);
}

/// The same over SSH.
#[test]
fn over_ssh_the_pointer_follows_cellix_and_ctrl_or_cmd_click_opens_an_agents_file() {
    pointer_and_ctrl_click(true);
}

fn pointer_and_ctrl_click(remote: bool) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir_all(folder.join("docs")).unwrap();
    std::fs::write(folder.join("docs/plan.txt"), "plant the rows\n").unwrap();
    std::fs::write(folder.join("report.txt"), "counted 27 baskets\n").unwrap();
    std::fs::write(folder.join("notes.txt"), "the notes say little\n").unwrap();
    let mut w = workspace(&home, &folder, &shell(&home), remote);
    w.until("drew the files", |t| t.contains("notes.txt"));

    let row = w.at("notes.txt", "notes.txt", 2);
    w.hover(row, Modifiers::NONE, CursorIcon::PointingHand, "a file row");
    w.click(row, PointerButton::Primary, Modifiers::NONE);
    w.until("opened notes.txt", |t| t.contains("the notes say little"));
    let words = w.at("the notes", "say", 1);
    w.hover(words, Modifiers::NONE, CursorIcon::Text, "a file's text");

    let send = |w: &mut Workspace, cmd| {
        let view = w.term.view.as_mut().unwrap();
        assert!(view.send(&cellix_wire::ClientMsg::Command(cmd)));
    };
    send(&mut w, cellix_wire::WireCommand::StartAgent("shell".into()));
    w.until("started the Terminal", |t| t.contains("shell-ready"));

    for (modifiers, name) in [(Modifiers::CTRL, "Ctrl"), (Modifiers::MAC_CMD, "Cmd")] {
        let path = w.at("Write(", "docs/plan.txt", 3);
        w.hover(
            path,
            Modifiers::NONE,
            CursorIcon::Text,
            "a terminal's words",
        );
        w.hover(
            path,
            modifiers,
            CursorIcon::PointingHand,
            &format!("{name} over a path"),
        );
        assert!(
            !w.text().contains("plant the rows"),
            "{name}: plan.txt isn’t in front yet"
        );
        w.click(path, PointerButton::Primary, modifiers);
        w.until(&format!("{name}+click opened docs/plan.txt"), |t| {
            t.contains("plant the rows")
        });
        let report = w.at("Wrote", "report.txt", 2);
        w.hover(
            report,
            modifiers,
            CursorIcon::PointingHand,
            &format!("{name} over report.txt"),
        );
        assert!(
            !w.text().contains("counted 27 baskets"),
            "{name}: report.txt isn't in front yet"
        );
        w.click(report, PointerButton::Primary, modifiers);
        w.until(&format!("{name}+click opened report.txt"), |t| {
            t.contains("counted 27 baskets")
        });
        let link = w.at("see https", "example.com", 2);
        w.hover(
            link,
            modifiers,
            CursorIcon::PointingHand,
            &format!("{name} over a link"),
        );
        w.hover(
            link,
            Modifiers::NONE,
            CursorIcon::Text,
            "a link without Ctrl",
        );
    }
    // A real secondary press is the menu, never Ctrl+click.
    let link = w.at("see https", "example.com", 2);
    w.click(link, PointerButton::Secondary, Modifiers::NONE);
    w.until("a right press gave the link's menu", |t| {
        t.contains("Open Link") && t.contains("Copy Link")
    });
    w.term.disconnect();
}

/// Where `text` is painted, `along` of its letters in, from a frame's words. The cell tier
/// paints a letter at a time and no spaces, so each row is put back together from where its
/// letters stand, and spaces in `text` are passed over.
fn painted_at(out: &FullOutput, text: &str, along: usize) -> Option<Pos2> {
    let mut rows: Vec<(f32, Vec<(Rect, String)>)> = Vec::new();
    for shape in &out.shapes {
        let egui::Shape::Text(t) = &shape.shape else {
            continue;
        };
        let rect = t.galley.rect.translate(t.pos.to_vec2());
        let piece = (rect, t.galley.text().to_owned());
        match rows
            .iter_mut()
            .find(|(y, _)| (y - rect.center().y).abs() < 2.)
        {
            Some((_, row)) => row.push(piece),
            None => rows.push((rect.center().y, vec![piece])),
        }
    }
    let wanted: String = text.chars().filter(|c| *c != ' ').collect();
    for (_, mut row) in rows {
        row.sort_by(|a, b| a.0.left().total_cmp(&b.0.left()));
        // Each letter of the row, where it stands in the piece it was painted in.
        let letters: Vec<(char, Pos2)> = row
            .iter()
            .flat_map(|(rect, words)| {
                let count = words.chars().count().max(1) as f32;
                words.chars().enumerate().map(move |(i, c)| {
                    let x = rect.left() + rect.width() * (i as f32 + 0.5) / count;
                    (c, egui::pos2(x, rect.center().y))
                })
            })
            .filter(|(c, _)| *c != ' ')
            .collect();
        let line: String = letters.iter().map(|(c, _)| *c).collect();
        if let Some(byte) = line.find(&wanted) {
            let first = line[..byte].chars().count();
            return letters.get(first + along).map(|(_, p)| *p);
        }
    }
    None
}

impl Workspace {
    /// Frames until `text` is painted; where it is, `along` characters in.
    pub(super) fn painted(&mut self, what: &str, text: &str, along: usize) -> Pos2 {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let out = self.frame(Vec::new());
            if let Some(at) = painted_at(&out, text, along) {
                return at;
            }
            assert!(
                Instant::now() < end,
                "never {what}: {}\n{:?}",
                self.term.diagnostics(),
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                        _ => None,
                    })
                    .take(60)
                    .collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Cellix run in Desktop's terminal, as Desktop draws it when drawing directly is off or the
/// far machine's Cellix can't: the pointer Cellix asks for (OSC 22) is the one shown, and
/// Ctrl+click and Cmd+click reach Cellix with their modifier, opening an agent's path.
#[test]
fn in_desktops_terminal_the_pointer_follows_cellix_and_ctrl_or_cmd_click_opens_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir_all(folder.join("docs")).unwrap();
    std::fs::write(folder.join("docs/plan.txt"), "plant the rows\n").unwrap();
    std::fs::write(folder.join("report.txt"), "counted 27 baskets\n").unwrap();
    std::fs::write(folder.join("notes.txt"), "the notes say little\n").unwrap();
    let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let profile = Profile::Local {
        executable,
        directory: folder.clone(),
        theme: "dark".into(),
    };
    let mut term = Terminal::pending(profile, None, false);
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
        .env("SHELL", shell(&home))
        .env("CELLIX_APART", "session");
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let mut w = Workspace {
        term,
        ctx: Context::default(),
        pointer: None,
        _stop: Some(StopWhatRuns {
            home: home.clone(),
            folder: folder.clone(),
        }),
    };
    let row = w.painted("drew the files", "notes.txt", 2);
    w.hover(row, Modifiers::NONE, CursorIcon::PointingHand, "a file row");
    let open = w.painted("the welcome's Open a Terminal", "Open a Terminal", 3);
    w.click(open, PointerButton::Primary, Modifiers::NONE);
    w.painted("started the Terminal", "shell-ready", 0);

    for (modifiers, name) in [(Modifiers::CTRL, "Ctrl"), (Modifiers::MAC_CMD, "Cmd")] {
        let path = w.painted("the agent's path", "Write(docs/plan.txt", 9);
        w.hover(path, Modifiers::NONE, CursorIcon::Text, "the agent's words");
        w.hover(
            path,
            modifiers,
            CursorIcon::PointingHand,
            &format!("{name} over a path"),
        );
        w.click(path, PointerButton::Primary, modifiers);
        w.painted(
            &format!("{name}+click opened docs/plan.txt"),
            "plant the rows",
            0,
        );
        let report = w.painted("the agent's other path", "to report.txt", 5);
        w.click(report, PointerButton::Primary, modifiers);
        w.painted(
            &format!("{name}+click opened report.txt"),
            "counted 27 baskets",
            0,
        );
    }
    w.term.disconnect();
}

/// Desktop's own shell panel beside the workspace, running `script` in `folder`: here as a
/// plain shell, or on another machine as the remote shell is, with the script standing in
/// for the shell `ssh` would start.
fn shell_panel(folder: &Path, script: &Path, remote: bool) -> Workspace {
    let term = if remote {
        let mut term = Terminal::pending(
            Profile::RemoteShell {
                alias: "far".into(),
                guest: false,
                keepalive: Some(15),
                remote: "exec sh".into(),
                directory: folder.display().to_string(),
            },
            None,
            false,
        );
        let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
            panic!("no command")
        };
        let mut command = Command::new(script);
        command.current_dir(folder);
        term.act(Some(Action::Launch {
            generation,
            command,
        }));
        term
    } else {
        Terminal::new(
            Profile::Shell {
                executable: script.to_owned(),
                directory: folder.to_owned(),
            },
            None,
        )
    };
    Workspace {
        term,
        ctx: Context::default(),
        pointer: None,
        // A shell of its own, which ends with it.
        _stop: None,
    }
}

/// In Desktop's own shell panel, Ctrl or Cmd over a path its output names or a web address
/// shows the hand and underlines it, and a click with it held opens it: a file in the
/// workspace's editor, at the line a `path:line` names, and a page in Desktop's browser. Here
/// a path to no file is no link; on another machine the workspace's server looks for it.
#[test]
fn ctrl_or_cmd_click_in_the_shell_panel_opens_a_file_at_its_line_or_a_page() {
    shell_links(false);
}

/// The same with the workspace and its shell on another machine over SSH.
#[test]
fn over_ssh_ctrl_or_cmd_click_in_the_shell_panel_opens_a_file_at_its_line_or_a_page() {
    shell_links(true);
}

fn shell_links(remote: bool) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir_all(folder.join("docs")).unwrap();
    std::fs::write(folder.join("docs/plan.txt"), "plant the rows\nwater them\n").unwrap();
    std::fs::write(folder.join("report.txt"), "counted 27 baskets\n").unwrap();
    let script = home.join("panel-shell");
    std::fs::write(
        &script,
        "#!/bin/sh\n\
         echo '● Write(docs/plan.txt)'\n\
         echo 'see docs/plan.txt:2 here'\n\
         echo 'Wrote report.txt and gone/missing.txt'\n\
         echo 'open https://example.com/shell/a now'\n\
         echo panel-ready\n\
         exec sleep 600\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut w = workspace(&home, &folder, &shell(&home), remote);
    w.until("drew the files", |t| t.contains("report.txt"));
    let mut s = shell_panel(&folder, &script, remote);
    s.painted("the panel's output", "panel-ready", 0);

    let file = |path: &str, line| links::Link::File {
        path: if remote {
            path.into()
        } else {
            folder.join(path).display().to_string()
        },
        line,
    };
    for (modifiers, name) in [(Modifiers::CTRL, "Ctrl"), (Modifiers::MAC_CMD, "Cmd")] {
        let plan = s.painted("the agent's path", "Write(docs/plan.txt", 9);
        s.hover(
            plan,
            Modifiers::NONE,
            CursorIcon::Default,
            "a path without Ctrl",
        );
        s.hover(
            plan,
            modifiers,
            CursorIcon::PointingHand,
            &format!("{name} over a path"),
        );
        let underlined = s.frame(Vec::new()).shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::LineSegment { points, .. }
                if (points[0].y - points[1].y).abs() < 0.1 && points[0].x < plan.x && plan.x < points[1].x)
        });
        assert!(underlined, "{name}: the path is underlined");
        s.click(plan, PointerButton::Primary, modifiers);
        assert_eq!(
            s.term.take_opened(),
            Some(file("docs/plan.txt", None)),
            "{name}"
        );

        let at_line = s.painted("the path with its line", "see docs/plan.txt:2", 5);
        s.click(at_line, PointerButton::Primary, modifiers);
        // As the tab hands it on each frame.
        crate::open_from_shell(&mut w.term, Some(&mut s.term), &w.ctx);
        w.until(
            &format!("{name}+click opened docs/plan.txt at line 2"),
            |t| t.contains("plant the rows") && t.contains("Ln 2"),
        );

        let report = s.painted("report.txt", "Wrote report.txt", 7);
        s.click(report, PointerButton::Primary, modifiers);
        crate::open_from_shell(&mut w.term, Some(&mut s.term), &w.ctx);
        w.until(&format!("{name}+click opened report.txt"), |t| {
            t.contains("counted 27 baskets")
        });

        let page = s.painted("the address", "open https://example.com/shell/a", 12);
        s.hover(
            page,
            modifiers,
            CursorIcon::PointingHand,
            &format!("{name} over an address"),
        );
        s.click(page, PointerButton::Primary, modifiers);
        assert_eq!(
            s.term.take_opened(),
            Some(links::Link::Url("https://example.com/shell/a".into())),
            "{name}"
        );

        let missing = s.painted("a path to no file", "gone/missing.txt", 3);
        s.click(missing, PointerButton::Primary, modifiers);
        if remote {
            assert_eq!(s.term.take_opened(), Some(file("gone/missing.txt", None)));
        } else {
            assert_eq!(s.term.take_opened(), None, "{name}: no file, no link");
        }
        // Let go, the pointer isn't the hand.
        s.hover(
            page,
            Modifiers::NONE,
            CursorIcon::Default,
            "an address without Ctrl",
        );
    }
    s.term.disconnect();
    w.term.disconnect();
}
