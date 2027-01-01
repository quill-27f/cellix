//! The Agents tab of a state window: the frame's own list, whose presses name what this
//! window was sent and whose menus the workspace makes and keeps.
use super::state_harness::*;
use super::*;
use cellix_agent::{AgentEvent, AgentState};
use cellix_components::state::window::Hit;
use cellix_wire::agents_list::Press;
use cellix_wire::state::{Action, SHELL};

/// The Agents icon at the window's top right.
const AGENTS: usize = 3;

fn says(core: &mut Core, session: &str, agent: &str, state: AgentState, detail: &str) {
    core.app_mut()
        .serve(cellix_agent::Request::Agent(AgentEvent {
            session: session.into(),
            agent: agent.into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
}

/// A workspace with an agent that asks, one that works, and two to start.
fn busy() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = two_files();
    let app = core.app_mut();
    app.tab_for("Claude Code", "s1");
    app.tab_for("Codex", "s2");
    app.pretend_agents(&["claude", "codex"]);
    says(
        &mut core,
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Claude Code asks to run make",
    );
    says(&mut core, "s2", "Codex", AgentState::Working, "Working");
    (dir, core)
}

fn mouse(kind: MouseKind, (x, y): (u16, u16)) -> Input {
    Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    }
}

/// Where the window's top row acts as `hit`.
fn place(client: &StateClient, hit: Hit) -> u16 {
    (0..client.grid.width())
        .find(|x| client.state.window.hit(*x, 0) == Some(hit))
        .unwrap_or_else(|| panic!("no {hit:?}: {}", client.grid.text()))
}

fn press_at(core: &mut Core, client: &mut StateClient, hit: Hit) {
    let at = (place(client, hit), 0);
    click(core, client, at);
}

fn click(core: &mut Core, client: &mut StateClient, at: (u16, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(mouse(kind, at));
    }
    settle(core, &mut [client]);
    client.draw();
}

fn open(core: &mut Core, client: &mut StateClient) {
    client.draw();
    press_at(core, client, Hit::Corner(AGENTS));
    settle_until(core, &mut [client], |c| c[0].grid.text().contains("START"));
}

/// The row of the side pane with `words`, and the column they start at.
fn row_of(client: &StateClient, words: &str) -> (u16, u16) {
    let from = client.state.window.layout().side.expect("a pane").tabs.x;
    (0..client.grid.height())
        .find_map(|y| {
            let row: Vec<String> = (from..client.grid.width())
                .map(|x| client.grid.cell(x, y).symbol.as_str().to_string())
                .collect();
            let at = row.concat().find(words)?;
            let cells = row.concat()[..at].chars().count() as u16;
            Some((from + cells, y))
        })
        .unwrap_or_else(|| panic!("no {words}: {}", client.grid.text()))
}

fn press(core: &mut Core, client: &mut StateClient, words: &str, kind: MouseKind) {
    let (x, y) = row_of(client, words);
    client.input(mouse(kind, (x + 1, y)));
    settle(core, &mut [client]);
    client.draw();
}

/// The list is the frame's, cell for cell, at every width.
#[test]
fn the_agents_tab_is_the_same_on_frames_and_on_state() {
    let (_dir, mut core) = busy();
    for width in [110u16, 150, 200, 260] {
        let mut state = StateClient::attach(&mut core, (width, 60));
        settle(&mut core, &mut [&mut state]);
        open(&mut core, &mut state);
        let mut frame = FrameClient::attach(&mut core, (width, 60));
        frame.settle(&mut core);
        let icon = place(&state, Hit::Corner(AGENTS));
        // The frames share one pane, where the icon closes the tab once it's there.
        if !frame.mirror.grid().text().contains("START") {
            frame.send(&mut core, mouse(MouseKind::Left, (icon, 0)));
            frame.settle(&mut core);
        }
        let pane = state.state.window.layout().side.expect("a pane").tabs;
        let text = |grid: &Grid| -> String {
            (0..59)
                .map(|y| {
                    let row = (pane.x..width).map(|x| grid.cell(x, y).symbol.as_str().to_string());
                    row.collect::<String>().trim_end().to_string() + "\n"
                })
                .collect()
        };
        let said = text(&state.grid);
        assert!(
            said.contains("NEEDS YOU") && said.contains("ROLES"),
            "{said}"
        );
        assert_eq!(said, text(frame.mirror.grid()), "{width} columns");
        // The icon stays amber over the open list.
        let ink = |grid: &Grid| {
            let mut cells = (icon..icon + 4).map(|x| grid.cell(x, 0));
            cells.find(|c| c.symbol.as_str() == "A").map(|c| c.style.fg)
        };
        assert_eq!(ink(&state.grid), Some(state.state.window.theme.attention));
        assert_eq!(ink(&state.grid), ink(frame.mirror.grid()));
    }
}

/// An agent's row brings its tab forward in the window that pressed, a starter starts there,
/// and the icon closes the tab again.
#[test]
fn a_state_windows_agents_tab_opens_and_starts_agents() {
    let (_dir, mut core) = busy();
    core.app_mut().stand_in_for_agents("cat");
    let mut a = StateClient::attach(&mut core, (200, 60));
    let mut b = StateClient::attach(&mut core, (200, 60));
    settle(&mut core, &mut [&mut a, &mut b]);
    let other = b.state.window.side.active;
    open(&mut core, &mut a);
    assert!(!b.grid.text().contains("START"), "{}", b.grid.text());
    let codex = core.app().state_shell().programs[1].id;
    press(&mut core, &mut a, "codex-1", MouseKind::Left);
    assert_eq!(a.state.window.side.active, Some(codex), "{}", a.grid.text());
    assert_eq!(b.state.window.side.active, other, "the other window stays");
    press_at(&mut core, &mut a, Hit::Corner(AGENTS));
    let before = core.app().state_shell().programs.len();
    // Under START, past the agents that run.
    let (x, y) = row_of(&a, "START");
    click(&mut core, &mut a, (x + 1, y + 3));
    let programs = core.app().state_shell().programs;
    assert_eq!(programs.len(), before + 1, "{}", a.grid.text());
    assert_eq!(a.state.window.side.active, programs.last().map(|p| p.id));
    press_at(&mut core, &mut a, Hit::Corner(AGENTS));
    press_at(&mut core, &mut a, Hit::Corner(AGENTS));
    assert!(!a.grid.text().contains("START"), "{}", a.grid.text());
}

/// The menus of an agent's row and a role's are the workspace's, in the window that asked,
/// and a row picked does what it says there. What the list no longer shows is refused.
#[test]
fn a_state_windows_agents_tab_has_the_rows_menus() {
    let (_dir, mut core) = busy();
    let mut a = StateClient::attach(&mut core, (200, 60));
    settle(&mut core, &mut [&mut a]);
    open(&mut core, &mut a);
    press(&mut core, &mut a, "codex-1", MouseKind::Right);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Stop…")
    });
    press(&mut core, &mut a, "Stop…", MouseKind::Left);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Stop codex-1?")
    });
    assert!(core.app().state_question().is_some());
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(core.app().state_question().is_none());
    a.draw();

    press(&mut core, &mut a, "Tester", MouseKind::Right);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Copy to This Project")
    });
    press(&mut core, &mut a, "Copy to This Project", MouseKind::Left);
    let root = core.app().workspace.root().to_path_buf();
    assert!(root.join(".cellix/roles/tester.md").is_file());

    // Edit opens the file in the window that asked.
    a.draw();
    press(&mut core, &mut a, "Tester", MouseKind::Right);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Copy to All My Projects")
    });
    press(&mut core, &mut a, "Edit", MouseKind::Left);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("tester.md")
    });

    // A name that isn't the row's, and a row that isn't there.
    for wrong in [
        Press::Start(0, "another".into()),
        Press::Role(90, "tester".into()),
    ] {
        let programs = core.app().state_shell().programs.len();
        let press = Action::Agents {
            press: wrong,
            menu: false,
        };
        let out = a.state.window.act_on(&a.state.replica, SHELL, press);
        a.out(out);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(core.app().state_shell().programs.len(), programs);
    }
}

/// The window asks the name itself, the one the agent has standing in the field.
#[test]
fn a_state_windows_agents_row_renames_its_agent() {
    let (_dir, mut core) = busy();
    let mut a = StateClient::attach(&mut core, (200, 60));
    settle(&mut core, &mut [&mut a]);
    open(&mut core, &mut a);
    press(&mut core, &mut a, "codex-1", MouseKind::Right);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Stop…")
    });
    let text = a.grid.text();
    assert!(text.find("Rename…").unwrap() < text.find("Stop…").unwrap());
    press(&mut core, &mut a, "Rename…", MouseKind::Left);
    a.draw();
    assert!(a.grid.text().contains("Rename tab"), "{}", a.grid.text());
    a.key(Key::Char('a'), true);
    a.typed("Reviewer");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        let programs = &c[0].state.replica.shell.programs;
        programs.iter().any(|p| p.label == "Reviewer")
    });
    a.draw();
    assert!(a.grid.text().contains("Reviewer"), "{}", a.grid.text());
}

/// A worktree's row shows its changes in Review in the window that pressed it, and no other.
#[test]
fn a_state_windows_agents_tab_reviews_a_worktree() {
    let (_dir, mut core, _) = super::state_review_tests::repo(40, 10);
    core.app_mut().pretend_agents(&["claude"]);
    let mut a = StateClient::attach(&mut core, (200, 60));
    let mut b = StateClient::attach(&mut core, (200, 60));
    settle(&mut core, &mut [&mut a, &mut b]);
    open(&mut core, &mut a);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("1 changed")
    });
    a.draw();
    press(&mut core, &mut a, "1 changed", MouseKind::Left);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("row 010 changed")
    });
    assert!(
        !b.grid.text().contains("row 010 changed"),
        "{}",
        b.grid.text()
    );
}
