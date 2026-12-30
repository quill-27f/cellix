//! Compass on the state route (1.32) through the real codec: a window that reads it is sent
//! what the workspace's Compass read, whole and again as it changes, and its presses do what
//! the same press does in the server's own window. A window from before is never told of it.

use super::state_harness::*;
use super::*;
use cellix_review::compass::{self as model, NeedKind, NewNote, NoteKind, Press};
use cellix_wire::state::{Act, Action, COMPASS, Change, Object, Outcome};

/// A workspace that is a repository with one commit, as Compass reads projects.
fn repository() -> (tempfile::TempDir, Core) {
    let (dir, core) = core_with(&[("README.md", "# Sync\n\nKeeps two folders the same.\n")]);
    let root = core.app().workspace.root().to_path_buf();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "."],
        &["commit", "-q", "-m", "Start"],
    ] {
        let done = std::process::Command::new("git")
            .args(args)
            .current_dir(&root)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    }
    (dir, core)
}

/// Presses `press` in the window's Compass, as its act with this serial.
fn press(client: &mut StateClient, serial: u64, press: Press) {
    let act = Act {
        epoch: client.state.replica.epoch,
        serial,
        target: COMPASS,
        revision: client
            .state
            .replica
            .compass
            .as_ref()
            .map_or(0, |c| c.revision),
        action: Action::Compass(press),
    };
    client.send(&ClientMsg::Act(act));
}

fn held(client: &StateClient) -> Option<&model::Shown> {
    client.state.replica.compass.as_ref().map(|c| &c.shown)
}

/// A 1.32 window is told Compass is a kind it's sent and holds it from its first snapshot.
/// Tracking the workspace from it tracks it here, and the read comes to it as the server's
/// Compass has it. An agent's note waiting for a yes comes to it as a need, and its yes goes
/// to the note: the need leaves both.
#[test]
fn compass_comes_to_a_state_window_and_its_presses_act_here() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    let mut client = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.state.replica.kinds.iter().any(|k| k == "Compass"),
        "{:?}",
        client.state.replica.kinds
    );
    let first = held(&client).expect("Compass in the first snapshot");
    assert!(first.tracked.is_empty(), "{first:?}");
    assert_eq!(first.folders, vec![(root.clone(), None)]);

    press(&mut client, 100, Press::Track { research: false });
    settle_until(&mut core, &mut [&mut client], |c| {
        held(c[0]).is_some_and(|s| s.projects.iter().any(|p| p.root == root))
    });
    assert_eq!(core.app().compass().tracking.tracked.len(), 1);
    assert_eq!(held(&client), Some(&core.app().state_compass()));

    let id = model::note(
        &root,
        NoteKind::Change,
        NewNote {
            title: "Sync over SSH".into(),
            why: "No server to run".into(),
            by: "claude".into(),
            ..NewNote::default()
        },
    )
    .unwrap();
    press(&mut client, 101, Press::Refresh);
    let waiting = |s: &model::Shown| {
        (s.projects.iter())
            .flat_map(|p| p.needs_shown())
            .any(|n| n.kind == NeedKind::Confirm && n.id == id)
    };
    settle_until(&mut core, &mut [&mut client], |c| {
        held(c[0]).is_some_and(waiting)
    });

    press(
        &mut client,
        102,
        Press::Answer {
            root: root.clone(),
            id: id.clone(),
            yes: true,
        },
    );
    settle_until(&mut core, &mut [&mut client], |c| {
        held(c[0]).is_some_and(|s| !waiting(s))
    });
    assert!(!waiting(&core.app().state_compass()));
    assert!(client.replies.is_empty(), "{:?}", client.replies);
}

/// A window that speaks 1.31 isn't told of Compass, is never sent it in a snapshot or a batch,
/// even as what's tracked changes, and a Compass press from it is refused.
#[test]
fn a_window_from_before_compass_is_never_sent_it() {
    let (_dir, mut core) = repository();
    let mut client = StateClient::attach_at(&mut core, (100, 30), state::COMPASS_MINOR - 1);
    let (server, mut conn) = cellix_wire::Pipe::pair();
    conn.send(&hello(
        state::COMPASS_MINOR - 1,
        cellix_wire::state::VERSION,
        (100, 30),
    ))
    .unwrap();
    core.connect(server).unwrap();
    settle(&mut core, &mut [&mut client]);
    core.app_mut().run(cellix_input::Command::CompassTrack);
    settle_until(&mut core, &mut [&mut client], |_| true);
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    let mut said = Vec::new();
    while core.app().compass().projects.is_empty() {
        assert!(
            Instant::now() < deadline,
            "Compass never read the workspace"
        );
        settle(&mut core, &mut [&mut client]);
        while let Some(msg) = conn.try_recv() {
            said.push(msg);
        }
    }
    press(&mut client, 100, Press::Refresh);
    for _ in 0..20 {
        settle(&mut core, &mut [&mut client]);
        while let Some(msg) = conn.try_recv() {
            said.push(msg);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    assert!(!client.state.replica.kinds.iter().any(|k| k == "Compass"));
    assert!(client.state.replica.compass.is_none());
    let start = (said.iter()).find_map(|m| match m {
        ServerMsg::StateStart(start) => Some(start.clone()),
        _ => None,
    });
    assert!(
        !start
            .expect("a state start")
            .kinds
            .iter()
            .any(|k| k == "Compass")
    );
    let compass_sent = said.iter().any(|m| match m {
        ServerMsg::Snapshot(s) => s.objects.iter().any(|o| matches!(o, Object::Compass(_))),
        ServerMsg::Delta(d) => d.changes.iter().any(|c| matches!(c, Change::Compass(_))),
        _ => false,
    });
    assert!(!compass_sent, "an older window was sent Compass");
    let refused = (client.replies.iter()).find(|r| r.serial == 100);
    assert_eq!(refused.map(|r| r.outcome), Some(Outcome::Rejected));
}

/// A state window's presses in a Brief act on the server's Compass as its own window's do,
/// here on a workspace's read-only preview, which acts on nothing tracked: the preview it asks
/// for is read, a piece of evidence it presses opens in the workspace, Refresh reads it again
/// as it changed, and a recommendation's action does nothing, as it does in a preview.
/// Deferring a selection, which no window offers, is refused.
#[test]
fn a_state_windows_brief_presses_act_on_the_servers_compass() {
    use cellix_review::compass::{BriefAct, BriefPress};
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    let mut proposal =
        crate::harness::preview("Check the first signal", &["engineering"], &[], None).unwrap();
    crate::harness::save(&root, &proposal).unwrap();
    let mut client = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut client]);
    press(&mut client, 100, Press::Preview { research: false });
    let report = |c: &StateClient| {
        held(c)
            .and_then(|s| s.preview.as_ref())
            .filter(|p| p.folder == root && !p.loading)
            .and_then(|p| p.report.clone())
    };
    settle_until(&mut core, &mut [&mut client], |c| report(c[0]).is_some());
    let read = report(&client).unwrap();
    let rec = read.brief.recommendations[0].clone();
    let link = (read.brief.findings.iter())
        .flat_map(|f| &f.evidence)
        .find(|e| e.contains(crate::harness::FILE_NAME))
        .cloned()
        .expect("the proposal among the evidence");
    let brief = |press| Press::Brief {
        root: root.clone(),
        preview: true,
        press,
    };

    press(
        &mut client,
        101,
        brief(BriefPress::Act(rec.id.clone(), BriefAct::Ignore)),
    );
    press(&mut client, 102, brief(BriefPress::Evidence(link)));
    press(
        &mut client,
        103,
        brief(BriefPress::Selected(BriefAct::Defer, vec![rec])),
    );
    settle_until(&mut core, &mut [&mut client], |c| {
        (c[0].state.replica.shell.tabs.iter()).any(|t| t.path.ends_with(crate::harness::FILE_NAME))
    });
    assert!(core.app().compass().brief_busy.is_none());
    assert!(cellix_review::todos::list(&root).is_empty());
    let refused: Vec<_> = (client.replies.iter())
        .map(|r| (r.serial, r.outcome))
        .collect();
    assert_eq!(refused, vec![(103, Outcome::Rejected)]);

    proposal.contract.objective = "Check the second signal".into();
    std::fs::write(
        root.join(crate::harness::FILE_NAME),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    press(&mut client, 104, brief(BriefPress::Refresh));
    settle_until(&mut core, &mut [&mut client], |c| {
        report(c[0]).is_some_and(|r| format!("{:?}", r.brief).contains("Check the second signal"))
    });
    assert!(core.app().compass().tracking.tracked.is_empty());
}

/// Presses the cell where `words` start on row `y` of the client's grid.
fn press_words(client: &mut StateClient, y: u16, words: &str) {
    use cellix_wire::{Input, Mods, MouseKind};
    let text = text_of(&client.grid);
    let row = text.lines().nth(usize::from(y)).unwrap_or_default();
    let byte = (row.find(words)).unwrap_or_else(|| panic!("no {words} on row {y}: {text}"));
    let x = row[..byte].chars().count() as f32 + 1.5;
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x,
        y: f32::from(y) + 0.5,
        mods: Mods::default(),
    });
}

/// Compass in a state window, against the server's own (#115 step 5's parity): the status
/// row's button opens All projects over the panes, a project's row opens its page, and the
/// page shows, cell for cell, what Compass's view draws there from the server's own Compass.
/// The server's view is told the page is open, as Desktop's Show Compass tells it.
#[test]
fn a_state_windows_compass_page_is_what_the_servers_compass_draws() {
    use cellix_components::compass::Source;
    use cellix_components::compass::view;
    use cellix_components::state::Window;

    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    let size = (120, 36);
    let foot = size.1 - 1;
    let mut client = StateClient::attach(&mut core, size);
    settle(&mut core, &mut [&mut client]);
    press(&mut client, 100, Press::Track { research: false });
    settle_until(&mut core, &mut [&mut client], |c| {
        held(c[0]).is_some_and(|s| s.fresh && s.projects.iter().any(|p| p.root == root))
    });

    press_words(&mut client, foot, "Compass");
    settle(&mut core, &mut [&mut client]);
    assert!(text_of(&client.grid).contains("All projects"));
    let name = view::folder_name(&root);
    // Its row in Where each one is, the last to start with its name.
    let y = (2..foot)
        .rev()
        .find(|y| {
            let text = text_of(&client.grid);
            let row = text.lines().nth(usize::from(*y)).unwrap_or_default();
            row.trim_start().starts_with(&name)
        })
        .unwrap_or_else(|| panic!("a row for {name}: {}", text_of(&client.grid)));
    press_words(&mut client, y, &name);
    // The look at it goes to the server, and what it changed comes back.
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while held(&client) != Some(&core.app().state_compass()) {
        assert!(
            Instant::now() < deadline,
            "the window never held the server's Compass"
        );
        settle(&mut core, &mut [&mut client]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    client.take();
    let title = format!("Compass: {name}");
    assert!(
        text_of(&client.grid)
            .lines()
            .next()
            .unwrap()
            .contains(&title),
        "{}",
        text_of(&client.grid)
    );

    let page = client.state.window.compass.page.clone().unwrap();
    let area = Window::compass_area(&client.state.window.layout()).unwrap();
    let theme = client.state.window.theme;
    let mut own = cellix_render::Grid::new(size.0, size.1, theme.text);
    let compass: &dyn Source = core.app().compass();
    view::page(
        Some(&mut own),
        area,
        (compass, &page, &root, false),
        (None, &theme, &cellix_render::CellMeasure),
    );
    let (window, server) = (text_of(&client.grid), text_of(&own));
    let rows = |text: &str| -> Vec<String> {
        (text.lines())
            .skip(usize::from(area.y))
            .take(usize::from(area.h))
            .map(|row| {
                (row.chars())
                    .skip(usize::from(area.x))
                    .take(usize::from(area.w))
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    };
    assert_eq!(rows(&window), rows(&server));
}

/// Compass's Open (1.38): a state window's press on a tracked project's file opens it in the
/// workspace, and the window, told which document alone, puts it in front at the line asked,
/// or at the line a Brief's evidence names. The server refuses a root it doesn't track, and a
/// file outside the project's folder by `..` or by a link that leads out; a window from
/// before 1.38 that sent it anyway is refused too.
#[test]
fn compass_opens_a_tracked_projects_file_for_a_state_window_and_nothing_outside_it() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    std::fs::create_dir(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/PLAN.md"), "# Plan\n\nSync\nOver SSH\n").unwrap();
    let away = tempfile::tempdir().unwrap();
    std::fs::write(away.path().join("secret.md"), "not the project's\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(away.path().join("secret.md"), root.join("docs/out.md")).unwrap();
    let mut client = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut client]);
    press(&mut client, 100, Press::Track { research: false });
    settle_until(&mut core, &mut [&mut client], |c| {
        held(c[0]).is_some_and(|s| s.tracked.iter().any(|t| t.folder == root))
    });
    let open =
        |client: &mut StateClient, serial, root: &std::path::Path, file: &str, line, evidence| {
            client.state.window.said = None;
            press(
                client,
                serial,
                Press::Open {
                    root: root.to_path_buf(),
                    file: file.into(),
                    line,
                    evidence,
                },
            );
        };

    open(&mut client, 101, &root, "docs/PLAN.md", Some(3), false);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].label_of_active().as_deref() == Some("PLAN.md")
    });
    assert_eq!(client.state.window.panes[0].view().caret, (2, 0));
    // A Brief's evidence names its line after the file.
    open(&mut client, 102, &root, "docs/PLAN.md:4", None, true);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.panes[0].view().caret == (3, 0)
    });

    let refused = |core: &mut Core, client: &mut StateClient, serial| {
        settle_until(core, &mut [client], |c| {
            c[0].replies.iter().any(|r| r.serial == serial)
        });
        let reply = (client.replies.iter())
            .find(|r| r.serial == serial)
            .unwrap();
        assert_eq!(reply.outcome, Outcome::Rejected, "{reply:?}");
        reply.correction.clone().unwrap_or_default()
    };
    open(&mut client, 103, away.path(), "secret.md", None, false);
    assert_eq!(
        refused(&mut core, &mut client, 103),
        "That isn't a project Compass tracks here"
    );
    for (serial, file, evidence) in [
        (104, "../secret.md", false),
        (105, "docs/../../secret.md", true),
        (106, "/etc/hosts", false),
        #[cfg(unix)]
        (107, "docs/out.md", false),
        #[cfg(unix)]
        (108, "docs/out.md", true),
    ] {
        open(&mut client, serial, &root, file, None, evidence);
        let why = refused(&mut core, &mut client, serial);
        assert!(
            why.contains("isn't inside the project's folder")
                || why.contains("unavailable in the workspace"),
            "{file}: {why}"
        );
    }
    assert_eq!(client.label_of_active().as_deref(), Some("PLAN.md"));
    let tabs = core.app().state_shell().tabs;
    assert!(
        !tabs.iter().any(|t| t.path.ends_with("secret.md")),
        "nothing outside the project was opened: {tabs:?}"
    );

    // A window from before 1.38 isn't served it.
    let mut old = StateClient::attach_at(&mut core, (100, 30), state::COMPASS_OPEN_MINOR - 1);
    settle(&mut core, &mut [&mut client, &mut old]);
    open(&mut old, 200, &root, "docs/PLAN.md", None, false);
    assert_eq!(
        refused(&mut core, &mut old, 200),
        "Not something this server does"
    );
}

/// Give's menu (1.40): a state window is sent who Give gives to, and a recommendation given
/// from its ▾'s menu is given as the server's own menu gives it: made the to-do it's given as,
/// then handed on. The server refuses a project it doesn't track, a preview, a recommendation
/// the Brief no longer has, and someone it doesn't know.
#[test]
fn a_state_windows_give_goes_where_its_menu_said_and_nowhere_else() {
    use cellix_wire::compass::{BriefPress, GiveTo};
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    // An agent's note the person hasn't answered is a recommendation of the Brief's.
    model::note(
        &root,
        NoteKind::Change,
        NewNote {
            title: "Sync over SSH".into(),
            why: "SSH keys are a hurdle for most people".into(),
            by: "claude".into(),
            ..NewNote::default()
        },
    )
    .unwrap();
    let mut client = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut client]);
    press(&mut client, 100, Press::Track { research: false });
    let sent = |c: &StateClient| {
        let shown = held(c)?;
        shown.give.as_ref()?;
        let brief = shown.briefs.iter().find(|(r, _)| *r == root)?;
        Some(brief.1.recommendations.first()?.id.clone())
    };
    settle_until(&mut core, &mut [&mut client], |c| sent(c[0]).is_some());
    let id = sent(&client).unwrap();
    // Who the window offers it to is who the server's own ▾ offers it to.
    assert_eq!(
        held(&client).unwrap().give.as_ref(),
        Some(&core.app().state_givers())
    );

    let give = |client: &mut StateClient, serial, root: &std::path::Path, preview, id: &str, to| {
        press(
            client,
            serial,
            Press::Brief {
                root: root.to_path_buf(),
                preview,
                press: BriefPress::GiveTo(id.into(), to),
            },
        );
    };
    let answer = |core: &mut Core, client: &mut StateClient, serial| {
        settle_until(core, &mut [client], |c| {
            c[0].replies.iter().any(|r| r.serial == serial)
        });
        let reply = (client.replies.iter())
            .find(|r| r.serial == serial)
            .unwrap();
        (reply.outcome, reply.correction.clone().unwrap_or_default())
    };
    let away = tempfile::tempdir().unwrap();
    for (serial, root, preview, id, to, said) in [
        (
            101,
            away.path(),
            false,
            id.as_str(),
            GiveTo::Lead,
            "That isn't a project Compass tracks here",
        ),
        (
            102,
            root.as_path(),
            true,
            id.as_str(),
            GiveTo::Lead,
            "Track this workspace to give its recommendations",
        ),
        (
            103,
            root.as_path(),
            false,
            "gone",
            GiveTo::Lead,
            "That recommendation isn't in the Brief now",
        ),
        (
            104,
            root.as_path(),
            false,
            id.as_str(),
            GiveTo::Unknown(rmpv::Value::from("Elsewhere")),
            "Not something this server does",
        ),
    ] {
        give(&mut client, serial, root, preview, id, to);
        assert_eq!(
            answer(&mut core, &mut client, serial),
            (Outcome::Rejected, said.to_string()),
            "{serial}"
        );
    }
    assert!(cellix_review::todos::list(&root).is_empty());

    // What the give came to reaches the window, as its own menu says it here: the to-do
    // another window asked for already is given, and to a tab that has closed, isn't. (A
    // to-do Compass makes is made by its reader from the machine's own tracking, which a
    // test's project isn't in, so it's made here as another window made it.)
    let todo = format!("brief-{id}");
    cellix_review::todos::add_as(
        &root,
        &todo,
        cellix_review::todos::New {
            text: "Sync over SSH",
            source: "compass-brief",
            ..Default::default()
        },
    )
    .unwrap();
    give(&mut client, 105, &root, false, &id, GiveTo::Tab(7));
    assert_eq!(
        answer(&mut core, &mut client, 105),
        (Outcome::Rejected, "That tab has closed.".to_string())
    );
    assert_eq!(cellix_review::todos::list(&root).len(), 1);
}

/// A research paper's figures in a state window (1.43): asked for, the server decodes each
/// for that window's own cell, off its loop, and sends its bitmap before the batch whose
/// Compass names it, by the path the page draws it by and its size in cells. The window holds
/// it for its page. A project Compass doesn't track is refused, and a window on cells, which
/// draws no pictures, is sent none.
#[test]
fn a_state_window_is_sent_a_research_papers_figures_decoded_for_its_cell() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    std::fs::create_dir_all(root.join("paper/figs")).unwrap();
    std::fs::write(
        root.join("paper/main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\section{Results}\n\\begin{figure}\n\
         \\includegraphics[width=\\linewidth]{figs/loss}\n\\caption{Loss falls with depth}\n\
         \\end{figure}\n\\end{document}\n",
    )
    .unwrap();
    let (wide, tall) = (320u32, 144u32);
    image::RgbaImage::from_pixel(wide, tall, image::Rgba([200, 40, 40, 255]))
        .save(root.join("paper/figs/loss.png"))
        .unwrap();
    let cell = (16u16, 36u16);
    let mut client =
        StateClient::attach_with_cell(&mut core, (120, 40), cellix_wire::MINOR, Some(cell));
    let mut cells = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut client, &mut cells]);
    press(&mut client, 100, Press::Track { research: true });
    let figure = root.join("paper/figs/loss.png");
    settle_until(&mut core, &mut [&mut client, &mut cells], |c| {
        held(c[0]).is_some_and(|s| {
            (s.projects.iter())
                .filter_map(|p| p.research.as_ref())
                .any(|r| r.figures.iter().any(|f| f.path.is_some()))
        })
    });

    press(&mut client, 101, Press::Pictures(root.clone()));
    press(&mut cells, 101, Press::Pictures(root.clone()));
    settle_until(&mut core, &mut [&mut client, &mut cells], |c| {
        held(c[0]).is_some_and(|s| !s.pictures.is_empty())
    });
    let pictures = &held(&client).unwrap().pictures;
    assert_eq!(pictures.len(), 1, "{pictures:?}");
    let pictured = &pictures[0];
    assert_eq!(pictured.path, figure);
    // Its own size, which fits, in this window's cells.
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        near(pictured.width, wide as f32 / f32::from(cell.0))
            && near(pictured.height, tall as f32 / f32::from(cell.1)),
        "{pictured:?}"
    );
    // Its pixels came before it, under the id it names.
    let head = (client.said.iter())
        .find_map(|m| match m {
            ServerMsg::Bitmap(head) if head.id == pictured.bitmap => Some(head),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the figure's bitmap: {:?}", client.said.len()));
    assert_eq!((head.width, head.height), (wide, tall));
    // And the window holds it for its page, as its replica draws it.
    let replica = client.state.replica.compass.as_ref().unwrap();
    let (bitmap, width, _) = replica.pictures.get(&figure).expect("held for the page");
    assert_eq!((bitmap.id, *width), (pictured.bitmap, pictured.width));

    // The window on cells draws none, so it's sent none.
    settle(&mut core, &mut [&mut client, &mut cells]);
    assert!(held(&cells).unwrap().pictures.is_empty());
    assert!(
        !cells.said.iter().any(|m| matches!(m, ServerMsg::Bitmap(_))),
        "no pictures to a window on cells"
    );

    // A folder Compass doesn't track isn't read.
    let away = tempfile::tempdir().unwrap();
    press(&mut client, 102, Press::Pictures(away.path().to_path_buf()));
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].replies.iter().any(|r| r.serial == 102)
    });
    let reply = client.replies.iter().find(|r| r.serial == 102).unwrap();
    assert_eq!(reply.outcome, Outcome::Rejected, "{reply:?}");
    assert_eq!(
        reply.correction.as_deref(),
        Some("That isn't a project Compass tracks here")
    );
}

#[test]
fn compass_uses_the_batch_budget_and_retries_the_whole_reading() {
    let (_dir, core) = repository();
    let mut link =
        super::state_compass::CompassLink::new(true, false, cellix_wire::Link::default());
    link.sidebar = true;
    let now = Instant::now();
    let mut room = 1;
    assert!(link.object(core.app(), now, 1, &mut room).is_none());
    assert!(link.owed);
    let mut room = state::BATCH_TEXT_MOST;
    let Some(Change::Compass(shown)) = link.change(core.app(), now, 2, &mut room) else {
        panic!("missing retry")
    };
    assert_eq!(
        shown.cost(state::BATCH_TEXT_MOST).unwrap(),
        state::BATCH_TEXT_MOST - room
    );
    assert!(!link.owed);
    let mut huge = *shown;
    huge.summary_agent = Some("x".repeat(state::BATCH_TEXT_MOST));
    assert_eq!(huge.cost(state::BATCH_TEXT_MOST / 2), None);
}

#[test]
fn compass_rechecks_a_press_even_before_the_next_read_and_keeps_older_presses() {
    let (_dir, mut core) = repository();
    let mut client = StateClient::attach(&mut core, (120, 40));
    let mut old = StateClient::attach_at(
        &mut core,
        (120, 40),
        cellix_wire::compass::SIDEBAR_SINCE - 1,
    );
    settle(&mut core, &mut [&mut client, &mut old]);
    let root = core.app().workspace.root().to_path_buf();
    // Both clients have the empty reading. A change to tracking is
    // authoritative even before the next batch has crossed the pipe.
    core.app_mut()
        .state_compass_press(Press::Track { research: true })
        .unwrap();
    press(&mut client, 100, Press::Untrack(root.clone()));
    settle(&mut core, &mut [&mut client, &mut old]);
    assert!(
        client
            .replies
            .iter()
            .any(|r| r.serial == 100 && r.outcome == Outcome::Conflict)
    );
    assert_eq!(core.app().state_compass().tracked.len(), 1);
    let act = Act {
        epoch: old.state.replica.epoch,
        serial: 101,
        target: COMPASS,
        revision: 0,
        action: Action::Compass(Press::Untrack(root)),
    };
    old.send(&ClientMsg::Act(act));
    settle(&mut core, &mut [&mut old, &mut client]);
    assert!(core.app().state_compass().tracked.is_empty());
}

#[test]
fn compass_charts_only_the_runs_watched_by_that_connection() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    for folder in ["train", "baseline"] {
        let picked = root.join("runs").join(folder);
        std::fs::create_dir_all(&picked).unwrap();
        std::fs::write(
            picked.join("results.json"),
            r#"{"method":"tiny","status":"done","metrics":{"loss":1.0}}"#,
        )
        .unwrap();
        std::fs::write(
            picked.join("history.jsonl"),
            r#"{"step":1,"metrics":{"loss":1.0}}"#,
        )
        .unwrap();
    }
    let mut a = StateClient::attach(&mut core, (160, 42));
    let mut b = StateClient::attach(&mut core, (160, 42));
    settle(&mut core, &mut [&mut a, &mut b]);
    press(&mut a, 100, Press::Track { research: true });
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients.iter().all(|c| {
            held(c).is_some_and(|s| {
                s.projects
                    .iter()
                    .any(|p| p.research.as_ref().is_some_and(|r| r.runs.len() == 2))
            })
        })
    });
    a.send(&ClientMsg::Command(cellix_wire::WireCommand::ShowCompass(
        true,
    )));
    let watch = |picked: &str| {
        Press::Chart(Some(cellix_wire::compass::RunWatch {
            root: root.clone(),
            run: Some(picked.to_owned()),
            pinned: Some("baseline".into()),
        }))
    };
    press(&mut a, 101, watch("../unlisted"));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.replies
            .iter()
            .any(|r| r.serial == 101 && r.outcome == Outcome::Rejected)
    );
    press(&mut a, 102, watch("train"));
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        held(clients[0]).is_some_and(|s| s.histories.len() == 2)
    });
    assert!(held(&b).unwrap().histories.is_empty());
    let many: String = (0..20000)
        .map(|i| format!("{{\"step\":{i},\"metrics\":{{\"loss\":1.0}}}}\n"))
        .collect();
    std::fs::write(root.join("runs/train/history.jsonl"), many).unwrap();
    press(&mut a, 103, watch("train"));
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        held(clients[0])
            .is_some_and(|s| s.chart_too_large && !s.projects.is_empty() && s.histories.is_empty())
    });
    a.send(&ClientMsg::Command(cellix_wire::WireCommand::ShowCompass(
        false,
    )));
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        !held(clients[0]).unwrap().chart_too_large && held(clients[0]).unwrap().histories.is_empty()
    });
}

#[test]
fn compass_answers_only_the_asking_windows_listed_notes_once() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    let catch_up = model::start_catch_up(&root, "Claude Code", "catch-up").unwrap();
    let note = |title: &str| {
        model::note(
            &root,
            NoteKind::Change,
            NewNote {
                title: title.into(),
                by: "Claude Code".into(),
                catch_up: Some(catch_up.clone()),
                why: "It came up in review".into(),
                ..NewNote::default()
            },
        )
        .unwrap()
    };
    let first = note("First reviewed note");
    let second = note("Second reviewed note");
    model::end_catch_up(&root, &catch_up, model::CatchUpEnd::Finished, "").unwrap();
    let mut a = StateClient::attach(&mut core, (160, 44));
    let mut b = StateClient::attach(&mut core, (160, 44));
    settle(&mut core, &mut [&mut a, &mut b]);
    press(&mut a, 100, Press::Track { research: false });
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients.iter().all(|c| {
            held(c).is_some_and(|s| {
                s.projects
                    .iter()
                    .any(|p| cellix_components::compass::view::review_notes(p).len() == 2)
            })
        })
    });
    for c in [&mut a, &mut b] {
        c.send(&ClientMsg::Command(cellix_wire::WireCommand::ShowCompass(
            true,
        )));
    }
    press(
        &mut a,
        101,
        Press::AskAll {
            root: root.clone(),
            yes: true,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    let yes = || Press::AnswerAll {
        asked: 101,
        confirm: true,
    };
    press(&mut b, 102, yes());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.replies
            .iter()
            .any(|r| r.serial == 102 && r.outcome == Outcome::Rejected)
    );
    assert!(model::notes(&root).iter().all(|n| !n.confirmed));
    let later = note("Added after the question");
    press(&mut a, 103, yes());
    settle(&mut core, &mut [&mut a, &mut b]);
    let notes = model::notes(&root);
    for id in [first, second] {
        assert!(notes.iter().any(|n| n.id == id && n.confirmed));
    }
    assert!(notes.iter().any(|n| n.id == later && !n.confirmed));
    press(&mut a, 104, yes());
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.replies
            .iter()
            .any(|r| r.serial == 104 && r.outcome != Outcome::Done)
    );
}

#[test]
fn compass_never_confirms_an_edited_note_from_its_previous_words() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    let id = model::note(
        &root,
        NoteKind::Change,
        NewNote {
            title: "Use the old policy".into(),
            by: "Claude Code".into(),
            ..NewNote::default()
        },
    )
    .unwrap();
    let mut client = StateClient::attach(&mut core, (160, 44));
    settle(&mut core, &mut [&mut client]);
    press(&mut client, 100, Press::Track { research: false });
    settle_until(&mut core, &mut [&mut client], |clients| {
        held(clients[0]).is_some_and(|s| {
            s.projects
                .iter()
                .any(|p| p.events.iter().any(|e| e.id == id))
        })
    });
    model::edit(&root, &id, "Withdraw the old policy", "").unwrap();
    press(
        &mut client,
        101,
        Press::Answer {
            root: root.clone(),
            id,
            yes: true,
        },
    );
    settle(&mut core, &mut [&mut client]);
    assert!(
        client
            .replies
            .iter()
            .any(|r| r.serial == 101 && r.outcome == Outcome::Conflict)
    );
    assert!(!model::notes(&root)[0].confirmed);
}

/// A slow window can press on an explicit project path after the reader
/// has finished scanning but before that reading has crossed the pipe.
#[test]
fn compass_rechecks_the_files_project_when_its_initial_scan_finishes_before_the_press() {
    let (_dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    core.app_mut()
        .state_compass_press(Press::Track { research: false })
        .unwrap();
    let mut link =
        super::state_compass::CompassLink::new(true, false, cellix_wire::Link::default());
    link.sidebar = true;
    let mut room = state::BATCH_TEXT_MOST;
    let Some(Object::Compass(first)) = link.object(core.app(), Instant::now(), 1, &mut room) else {
        panic!("first reading")
    };
    assert!(first.tracked.iter().any(|t| t.folder == root));
    assert!(first.projects.is_empty());
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while core.app().compass().project(&root).is_none() {
        assert!(Instant::now() < deadline, "no project");
        core.app_mut().poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let open = Press::Open {
        root: root.clone(),
        file: "README.md".into(),
        line: Some(1),
        evidence: false,
    };
    assert!(
        link.current(core.app(), 1, &open),
        "a scan completed, the same project and path are still there"
    );
    link.pressed();
    assert!(matches!(
        link.change(core.app(), Instant::now(), 2, &mut room),
        Some(Change::Compass(_))
    ));
    assert!(
        link.current(core.app(), 1, &open),
        "the scan crossed the press"
    );
    core.app_mut()
        .state_compass_press(Press::Untrack(root))
        .unwrap();
    assert!(!link.current(core.app(), 1, &open), "no longer tracked");
}

/// Freeze a press on batch 7. A new reading goes out on batch 8 before
/// the press reaches the server. No sleeps or assumptions about link speed.
fn crossed_press(
    choose: impl FnOnce(&std::path::Path) -> Press,
    between: impl FnOnce(&mut Core, &std::path::Path),
    accepted: bool,
) -> (tempfile::TempDir, Core, state::Link) {
    let (dir, mut core) = repository();
    let root = core.app().workspace.root().to_path_buf();
    for folder in ["train", "base"] {
        let path = root.join("runs").join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("results.json"),
            format!(r#"{{"method":"{folder}","status":"running","metrics":{{"loss":1.0}}}}"#),
        )
        .unwrap();
    }
    std::fs::write(
        root.join("runs/suggestions.json"),
        r#"[{"id":"try","technique":"Tuning","paper":"Smith","cost":"two days"}]"#,
    )
    .unwrap();
    core.app_mut()
        .state_compass_press(Press::Track { research: true })
        .unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while core.app().compass().project(&root).is_none() {
        assert!(Instant::now() < deadline, "reading the study");
        core.app_mut().poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut link = state::Link::for_minor(
        1,
        1,
        cellix_wire::compass::SIDEBAR_SINCE,
        Default::default(),
    );
    link.show_compass(true);
    let mut room = state::BATCH_TEXT_MOST;
    link.compass
        .object(core.app(), Instant::now(), 7, &mut room)
        .unwrap();
    let press = choose(&root);
    assert!(
        link.compass.current(core.app(), 7, &press),
        "{press:?} was offered"
    );
    between(&mut core, &root);
    link.compass.pressed();
    link.compass
        .change(core.app(), Instant::now(), 8, &mut room)
        .expect("a new reading");
    assert_eq!(
        link.compass.current(core.app(), 7, &press),
        accepted,
        "{press:?}"
    );
    link.act(
        core.app_mut(),
        &mut state::Shared::default(),
        Act {
            epoch: 1,
            serial: 1,
            target: COMPASS,
            revision: 7,
            action: Action::Compass(press),
        },
    );
    (dir, core, link)
}

fn looked(core: &mut Core, root: &std::path::Path) {
    core.app_mut()
        .state_compass_press(Press::Looked(vec![root.to_owned()]))
        .unwrap();
}

fn todo_of_run(root: &std::path::Path) -> Press {
    Press::ProjectTodo(
        root.to_owned(),
        "Check the run \"train\" once it finishes".into(),
    )
}

fn plan(root: &std::path::Path) -> Press {
    Press::ProjectRun(root.to_owned(), "try".into())
}

fn pin(root: &std::path::Path) -> Press {
    Press::Chart(Some(cellix_wire::compass::RunWatch {
        root: root.to_owned(),
        run: Some("train".into()),
        pinned: Some("base".into()),
    }))
}

#[test]
fn compass_adds_the_offered_todo_across_an_unrelated_reading() {
    let (_dir, core, _) = crossed_press(todo_of_run, looked, true);
    let todos = cellix_review::todos::list(core.app().workspace.root());
    assert_eq!(todos[0].text, "Check the run \"train\" once it finishes");
}

#[test]
fn compass_plans_the_offered_run_across_an_unrelated_reading() {
    let (_dir, core, _) = crossed_press(plan, looked, true);
    let todos = cellix_review::todos::list(core.app().workspace.root());
    assert_eq!(todos[0].text, "Try Tuning from Smith");
}

#[test]
fn compass_pins_the_offered_run_across_an_unrelated_reading_and_forgets_older_presses() {
    let (_dir, core, mut link) = crossed_press(pin, looked, true);
    let mut room = state::BATCH_TEXT_MOST;
    let Some(Change::Compass(shown)) =
        link.compass
            .change(core.app(), Instant::now(), 9, &mut room)
    else {
        panic!("no chart sent")
    };
    assert_eq!(shown.histories[1].folder, "base");
    let press = pin(core.app().workspace.root());
    assert!(link.compass.current(core.app(), 8, &press));
    assert!(!link.compass.current(core.app(), 7, &press));
    link.compass
        .object(core.app(), Instant::now(), 10, &mut room)
        .unwrap();
    assert!(
        !link.compass.current(core.app(), 9, &press),
        "a snapshot starts over"
    );
}

#[test]
fn compass_untracks_the_offered_project_across_an_unrelated_reading() {
    let (_dir, core, _) = crossed_press(|r| Press::Untrack(r.to_owned()), looked, true);
    assert!(core.app().compass().tracking.tracked.is_empty());
}

#[test]
fn compass_refuses_to_untrack_when_the_kind_changed_at_the_same_root() {
    let (_dir, core, _) = crossed_press(
        |r| Press::Untrack(r.to_owned()),
        |core, root| {
            core.app_mut()
                .state_compass_press(Press::SwitchKind(root.to_owned()))
                .unwrap();
        },
        false,
    );
    assert_eq!(
        core.app().compass().tracking.tracked[0].kind,
        model::Kind::Product
    );
}

/// A suggestion with the same id but a different cost is different work.
/// The to-do for a finished run and the pin on a missing run are gone too.
fn change_study(core: &mut Core, root: &std::path::Path) {
    std::fs::write(
        root.join("runs/suggestions.json"),
        r#"[{"id":"try","technique":"Tuning","paper":"Smith","cost":"three weeks"}]"#,
    )
    .unwrap();
    std::fs::write(
        root.join("runs/train/results.json"),
        r#"{"method":"train","status":"done","metrics":{"loss":0.5}}"#,
    )
    .unwrap();
    std::fs::remove_file(root.join("runs/base/results.json")).unwrap();
    core.app_mut().state_compass_press(Press::Refresh).unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    loop {
        core.app_mut().poll();
        let study = core
            .app()
            .compass()
            .project(root)
            .unwrap()
            .research
            .as_ref()
            .unwrap();
        if study.runs.len() == 1
            && study.runs[0].completed()
            && study.scout.as_ref().unwrap().suggestions[0].cost == "three weeks"
        {
            return;
        }
        assert!(Instant::now() < deadline, "re-reading the study");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn compass_refuses_a_plan_whose_cost_changed_under_the_same_id() {
    let (_dir, core, _) = crossed_press(plan, change_study, false);
    assert!(cellix_review::todos::list(core.app().workspace.root()).is_empty());
}

#[test]
fn compass_refuses_a_todo_for_a_run_that_has_finished() {
    let (_dir, core, _) = crossed_press(todo_of_run, change_study, false);
    assert!(cellix_review::todos::list(core.app().workspace.root()).is_empty());
}

#[test]
fn compass_refuses_a_pin_when_the_pinned_folder_disappears() {
    let (_dir, _core, _) = crossed_press(pin, change_study, false);
}
