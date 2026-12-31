//! The card where an agent asks to start another, in a state window: the frame's own card,
//! answered only by a press on what that window showed, whole and long enough.
use super::state_harness::*;
use super::*;
use cellix_wire::consent::Choice;
use cellix_wire::state::{Action, SHELL};
use std::time::Instant;

const ASKS: &str = "Claude Code wants to start Codex";

fn mouse(kind: MouseKind, (x, y): (u16, u16)) -> Input {
    Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    }
}

fn spot(client: &StateClient, words: &str) -> (u16, u16) {
    let text = client.grid.text();
    (text.lines().enumerate())
        .find_map(|(y, row)| {
            let at = row.find(words)?;
            Some((row[..at].chars().count() as u16 + 1, y as u16))
        })
        .unwrap_or_else(|| panic!("no {words}:\n{text}"))
}

fn press(core: &mut Core, client: &mut StateClient, at: (u16, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(mouse(kind, at));
    }
    settle(core, &mut [client]);
    client.draw();
}

fn told() -> Vec<(String, String)> {
    crate::app::App::answers_told()
}

/// A window that shows card `card`, with a program in its side pane.
fn asked(size: (u16, u16), card: u32) -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core) = two_files();
    core.app_mut().start_stand_in("Claude Code", "cat");
    core.app_mut().ask_to_start(card, "Read the queue");
    let mut a = StateClient::attach(&mut core, size);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    (dir, core, a)
}

/// The card is the frame's, cell for cell, over the side pane and with none.
#[test]
fn the_card_that_asks_to_start_an_agent_is_the_same_on_frames_and_on_state() {
    for (width, pane) in [(110u16, true), (150, true), (200, true), (150, false)] {
        let (_dir, mut core) = two_files();
        if pane {
            core.app_mut().start_stand_in("Claude Code", "cat");
        }
        let long = "Read the queue and say what is wrong with it. ".repeat(12);
        core.app_mut().ask_to_start(3, &long);
        let mut state = StateClient::attach(&mut core, (width, 44));
        settle(&mut core, &mut [&mut state]);
        state.draw();
        let mut frame = FrameClient::attach(&mut core, (width, 44));
        frame.settle(&mut core);
        let card = |grid: &Grid| -> Vec<String> {
            let rows: Vec<String> = grid.text().lines().map(str::to_string).collect();
            let top = (rows.iter().position(|r| r.contains(ASKS)))
                .unwrap_or_else(|| panic!("{width}, {pane}:\n{}", rows.join("\n")));
            let from = rows[top][..rows[top].find(ASKS).unwrap()].chars().count() - 3;
            let foot = rows.iter().position(|r| r.contains("[Allow]")).unwrap();
            (rows[top..=foot].iter())
                .map(|row| row.chars().skip(from).collect::<String>().trim_end().into())
                .collect()
        };
        let shown = card(&state.grid);
        assert_eq!(shown, card(frame.mirror.grid()), "{width}, {pane}");
    }
}

/// Each button answers the card it was on, once, and a menu over it takes it out of reach.
#[test]
fn a_state_window_answers_an_agents_wish_to_start_another() {
    for (label, choice) in [
        ("[Allow]", "Allow"),
        ("[Always Allow Here]", "Always Allow Here"),
        ("[Deny]", "Deny"),
    ] {
        let (_dir, mut core, mut a) = asked((160, 40), 7);
        a.key(Key::Char('p'), true);
        a.draw();
        assert!(!a.grid.text().contains(ASKS), "{}", a.grid.text());
        a.key(Key::Esc, false);
        a.draw();
        let at = spot(&a, label);
        press(&mut core, &mut a, at);
        press(&mut core, &mut a, at);
        let key = "start:reviewer#7".to_string();
        assert_eq!(told(), [(key, choice.to_string())], "{label}");
    }
}

/// Nothing is granted by a press before the card can have been read, on one the window cuts
/// short, or on one another took the place of; nor by a window that says so of itself.
#[test]
fn a_state_window_grants_nothing_on_a_card_not_read() {
    let (_dir, mut core, mut a) = asked((160, 40), 7);
    let allow = spot(&a, "[Allow]");
    a.state.window.unseen();
    a.state.draw(&mut a.grid, &a.measure);
    a.state.presented_at(Instant::now());
    a.hold_picture = true;
    press(&mut core, &mut a, allow);
    assert_eq!(told(), []);
    assert!(a.grid.text().contains(ASKS));
    a.hold_picture = false;

    for (card, ms) in [("7", 10), ("8", 5_000)] {
        let action = Action::Consent {
            card: card.into(),
            choice: Choice::Allow,
            ms,
        };
        let out = a.state.window.act_on(&a.state.replica, SHELL, action);
        a.out(out);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(told(), [], "card {card} after {ms} ms");
    }

    // Too short a window for all of it: its buttons are in view and a line of it isn't.
    let (_dir, mut core, mut a) = asked((160, 40), 9);
    let deny = spot(&a, "[Deny]");
    let bottom = deny.1 + 1;
    drop((core, a));
    let (_dir, short, b) = asked((160, bottom), 9);
    core = short;
    a = b;
    let allow = spot(&a, "[Allow]");
    press(&mut core, &mut a, allow);
    assert_eq!(told(), [], "{}", a.grid.text());
    let deny = spot(&a, "[Deny]");
    press(&mut core, &mut a, deny);
    assert_eq!(told().len(), 1, "Deny stands whole:\n{}", a.grid.text());
}
