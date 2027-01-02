//! Plan decisions through the real wire and independently drawn windows.
use super::state_harness::press_word as press;
use super::state_harness::*;
use super::*;
use cellix_agent::{Decision, Request};
use std::sync::mpsc::{Receiver, channel};

fn offer(core: &mut Core, dir: &std::path::Path) -> Receiver<Decision> {
    let path = dunce::canonicalize(dir.join("plan.md")).unwrap();
    let (reply, result) = channel();
    core.app_mut().serve(Request::Plan { path, reply });
    // The test injects the request directly, outside Core::step. Notify every
    // window as that loop does when Core::serve has delivered a request.
    core.stale_all();
    result
}

/// Shows the plan as its source in `client`, as Show Source does.
fn as_source(core: &mut Core, client: &mut StateClient) {
    let window = &mut client.state.window;
    let command = cellix_input::Command::MarkdownPreview;
    let out = window.command(&mut client.state.replica, command, &*client.measure);
    client.out(out.unwrap());
    settle(core, &mut [client]);
}

/// A plan that waits is read as its page, as on frames, and edited, sent back or approved
/// there: a state window showed its Markdown source.
#[test]
fn a_plan_is_read_edited_and_approved_on_its_page_in_a_state_window() {
    let (dir, mut core) = core_with(&[("plan.md", "# Plan\n\nWrite the **tests** first.\n")]);
    let mut a = StateClient::attach(&mut core, (118, 38));
    settle(&mut core, &mut [&mut a]);
    let answer = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(text.contains("is waiting on this plan"), "{text}");
    assert!(text.contains("Write the tests first."), "{text}");
    assert!(!text.contains("# Plan") && !text.contains("**"), "{text}");
    // Show Source and back.
    as_source(&mut core, &mut a);
    assert!(a.grid.text().contains("Write the **tests** first."));
    as_source(&mut core, &mut a);
    assert!(a.grid.text().contains("Write the tests first."));
    press(&mut a, "first.");
    a.key(Key::End, false);
    a.typed(" Then ship.");
    settle(&mut core, &mut [&mut a]);
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        answer.try_recv(),
        Ok(Decision::Approve(Some(
            "# Plan\n\nWrite the **tests** first. Then ship.\n".into()
        )))
    );
}

#[test]
fn the_plan_bar_answers_only_the_request_presented_in_that_window() {
    let (dir, mut core) = core_with(&[("plan.md", "# Plan\n\nWrite the tests.\n")]);
    let mut a = StateClient::attach(&mut core, (118, 38));
    let mut b = StateClient::attach(&mut core, (64, 34));
    let first = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("waiting on this plan"),
        "{}",
        a.grid.text()
    );
    assert!(b.grid.text().contains("Send back"));
    let (x, y) = (0..a.grid.height())
        .find_map(|y| {
            let row = a.grid.row_text(y);
            row.find("[Approve]")
                .map(|i| (row[..i].chars().count() as u16, y))
        })
        .unwrap();
    // Cell terminals have no painted button behind the letters.
    assert_ne!(a.grid.cell(x, y).style.bg, a.grid.cell(x - 1, y).style.bg);
    press(&mut a, "[Approve]");
    // B has not yet read any changes.
    settle(&mut core, &mut [&mut a]);
    assert!(matches!(first.try_recv(), Ok(Decision::Approve(None))));
    let second = offer(&mut core, dir.path());
    press(&mut b, "[Approve]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(second.try_recv().is_err());
    press(&mut b, "Send back");
    b.typed("Cover retries");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.grid.text().contains("Cover retries"));
    assert!(!a.grid.text().contains("Cover retries"));
    b.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        matches!(second.try_recv(),Ok(Decision::SendBack(text)) if text.contains("Cover retries"))
    );
    assert!(!a.grid.text().contains("waiting on this plan"));
}

#[test]
fn a_plan_decision_waits_for_the_right_tab_and_the_current_text() {
    use cellix_wire::state::{Action, PLAN_SINCE, PlanDecision};
    let (dir, mut core) = core_with(&[("notes.txt", "private\n"), ("plan.md", "Old plan\n")]);
    let mut a = StateClient::attach(&mut core, (112, 38));
    let mut legacy = StateClient::attach_at(&mut core, (112, 38), PLAN_SINCE - 1);
    let decision = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut legacy]);
    assert!(legacy.state.replica.shell.plan.is_none());
    assert!(a.grid.text().contains("private"));
    let seen = *a.state.replica.shell.plan.clone().unwrap();
    let answer = |c: &mut StateClient, ms| {
        let out = c.state.window.act_on(
            &c.state.replica,
            seen.document,
            Action::Plan {
                seen: Box::new(seen.clone()),
                decision: PlanDecision::Approve(None),
                ms,
            },
        );
        c.out(out);
    };
    answer(&mut a, 600);
    answer(&mut legacy, 600);
    settle(&mut core, &mut [&mut a, &mut legacy]);
    assert!(decision.try_recv().is_err());
    press(&mut a, "Review plan");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("Old plan"));
    answer(&mut a, 299);
    settle(&mut core, &mut [&mut a]);
    assert!(decision.try_recv().is_err());
    let mut b = StateClient::attach(&mut core, (112, 38));
    settle(&mut core, &mut [&mut a, &mut b]);
    b.typed("Updated ");
    settle(&mut core, &mut [&mut b]);
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(decision.try_recv().is_err());
    assert!(
        a.grid.text().contains("Updated Old plan"),
        "{}",
        a.grid.text()
    );
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        matches!(decision.try_recv(),Ok(Decision::Approve(Some(text))) if text=="Updated Old plan\n")
    );
}

#[test]
fn replacing_a_plan_cannot_redirect_a_palette_choice_or_feedback_draft() {
    let (dir, mut core) = core_with(&[("plan.md", "First\n")]);
    let mut a = StateClient::attach(&mut core, (112, 38));
    let mut b = StateClient::attach(&mut core, (112, 38));
    let mut c = StateClient::attach(&mut core, (112, 38));
    let first = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut b, &mut c]);
    b.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    b.typed("Approve Plan");
    press(&mut c, "Send back");
    c.typed("Only about the first");
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a]);
    assert!(matches!(first.try_recv(), Ok(Decision::Approve(None))));
    let next = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut b, &mut c]);
    b.key(Key::Enter, false);
    c.typed(" plan");
    c.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b, &mut c]);
    assert!(next.try_recv().is_err());
    let text = c.grid.text();
    assert!(
        text.contains("Plan changed") && text.contains("Only about the first plan"),
        "{text}"
    );
    assert!(!b.grid.text().contains("Only about"));
    c.key(Key::Esc, false);
    settle(&mut core, &mut [&mut c]);
    assert!(!c.grid.text().contains("Only about"));
    std::fs::write(dir.path().join("plan.md"), "Replaced externally\n").unwrap();
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a]);
    assert!(next.try_recv().is_err());
}

#[test]
fn a_remote_plan_choice_belongs_to_one_window_and_one_destination() {
    let (dir, mut core) = core_with(&[("plan.md", "First\n")]);
    let mut a = StateClient::attach(&mut core, (118, 38));
    let mut b = StateClient::attach(&mut core, (64, 34));
    core.app_mut()
        .pretend_machines(vec![crate::handoff::Machine {
            name: "build-box".into(),
            destination: "dev@placeholder.invalid".into(),
        }]);
    let result = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut b]);
    press(&mut a, "Approve on…");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("dev@placeholder.invalid"),
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains("build-box"));
    core.app_mut().pretend_machines(Vec::new());
    press(&mut a, "build-box");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("machine changed"),
        "{}",
        a.grid.text()
    );
    assert!(result.try_recv().is_err());
    press(&mut b, "[Approve]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(matches!(result.try_recv(), Ok(Decision::Approve(None))));
}

#[test]
fn reconnecting_or_replacing_a_plan_invalidates_the_machine_list() {
    use cellix_wire::state::{Action, PLAN_MACHINE_SINCE, PlanDecision};
    let (dir, mut core) = core_with(&[("plan.md", "First\n")]);
    let mut a = StateClient::attach(&mut core, (64, 34));
    let mut old = StateClient::attach_at(&mut core, (104, 34), PLAN_MACHINE_SINCE - 1);
    settle(&mut core, &mut [&mut a, &mut old]);
    old.state.replica.minor = PLAN_MACHINE_SINCE - 1;
    core.app_mut()
        .pretend_machines(vec![crate::handoff::Machine {
            name: "build-box".into(),
            destination: "dev@placeholder.invalid".into(),
        }]);
    let first = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(old.grid.text().contains("[Approve]"));
    assert!(!old.grid.text().contains("Approve on…"));
    press(&mut a, "Approve on…");
    settle(&mut core, &mut [&mut a, &mut old]);
    assert!(a.grid.text().contains("build-box"), "{}", a.grid.text());
    let serial = a.state.replica.through;
    let choose = |window: &mut StateClient| {
        let plan = *window.state.replica.shell.plan.clone().unwrap();
        let out = window.state.window.act_on(
            &window.state.replica,
            plan.document,
            Action::Plan {
                seen: Box::new(plan),
                decision: PlanDecision::On { serial, index: 0 },
                ms: 600,
            },
        );
        window.out(out);
    };
    let mut fresh = StateClient::attach(&mut core, (118, 38));
    settle(&mut core, &mut [&mut fresh]);
    choose(&mut fresh);
    settle(&mut core, &mut [&mut fresh]);
    assert!(
        fresh.grid.text().contains("Choose a machine again"),
        "{}",
        fresh.grid.text()
    );
    assert!(first.try_recv().is_err());
    press(&mut old, "[Approve]");
    settle(&mut core, &mut [&mut old]);
    assert!(matches!(first.try_recv(), Ok(Decision::Approve(None))));
    let next = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("build-box"));
    choose(&mut a);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Choose a machine again"),
        "{}",
        a.grid.text()
    );
    assert!(next.try_recv().is_err());
}

#[test]
fn the_machine_menu_waits_for_a_visible_choice_and_keeps_keys_out_of_the_plan() {
    let (dir, mut core) = core_with(&[("plan.md", "First\n")]);
    let mut a = StateClient::attach(&mut core, (106, 36));
    core.app_mut()
        .pretend_machines(vec![crate::handoff::Machine {
            name: "build-box".into(),
            destination: "dev@placeholder.invalid".into(),
        }]);
    let first = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a]);
    press(&mut a, "Approve on…");
    a.typed("pending");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("build-box"));
    core.app_mut().pretend_machines(Vec::new());
    a.key(Key::Down, false);
    a.input(Input::Key {
        key: Key::Enter,
        mods: Default::default(),
        repeat: true,
    });
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("build-box"));
    a.state.window.unseen();
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(
        text.contains("Check the current plan") && !text.contains("pending"),
        "{text}"
    );
    press(&mut a, "Approve on…");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("Add a machine"), "{}", a.grid.text());
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("Add a machine"));
    assert!(first.try_recv().is_err());
}

#[test]
fn a_wrapped_plan_step_keeps_the_mouse_keys_and_edit_on_the_source_line() {
    let line = "3. Review the README's usage section for the export. Independent of the others.";
    let text = format!("Steps\n{line}\nNext item\n");
    let (dir, mut core) = core_with(&[("plan.md", &text)]);
    let mut a = StateClient::attach(&mut core, (64, 34));
    let mut b = StateClient::attach(&mut core, (184, 38));
    let answer = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a, &mut b]);
    as_source(&mut core, &mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Independent of the others."),
        "{}",
        a.grid.text()
    );
    assert!(b.grid.text().contains(line));
    press(&mut a, "Independent");
    let col = line.find("Independent").unwrap();
    assert_eq!(a.state.window.panes[0].view().caret, (1, col));
    a.key(Key::Up, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (1, 0));
    a.key(Key::Down, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (1, col));
    a.key(Key::End, false);
    a.typed(" Done");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("others. Done"), "{}", a.grid.text());
    assert!(b.grid.text().contains(&format!("{line} Done")));
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        answer.try_recv(),
        Ok(Decision::Approve(Some(format!(
            "Steps\n{line} Done\nNext item\n"
        ))))
    );
}

#[test]
fn one_plan_line_taller_than_the_window_scrolls_to_its_last_word() {
    let text = format!("{}lastword\n", "Review this step carefully. ".repeat(120));
    let (dir, mut core) = core_with(&[("plan.md", &text)]);
    let mut a = StateClient::attach(&mut core, (52, 22));
    let _answer = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a]);
    as_source(&mut core, &mut a);
    assert!(!a.grid.text().contains("lastword"));
    for _ in 0..12 {
        a.key(Key::PageDown, false);
        settle(&mut core, &mut [&mut a]);
    }
    assert!(a.grid.text().contains("lastword"), "{}", a.grid.text());
    press(&mut a, "lastword");
    assert_eq!(
        a.state.window.panes[0].view().caret,
        (0, text.find("lastword").unwrap())
    );
    a.key(Key::Home, false);
    a.key(Key::Home, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (0, 0));
    assert!(a.grid.text().contains("Review this step"));
    assert!(!a.grid.text().contains("lastword"));
}

#[test]
fn scrolling_a_wrapped_plan_keeps_its_place_on_resize_and_selects_wide_text() {
    let line = format!("{}界面 check", "Step with a long description. ".repeat(80));
    let (dir, mut core) = core_with(&[("plan.md", &line)]);
    let mut a = StateClient::attach(&mut core, (56, 25));
    let answer = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a]);
    as_source(&mut core, &mut a);
    a.input(Input::Mouse {
        kind: MouseKind::ScrollDown,
        x: 15.,
        y: 6.,
        steps: 100,
        mods: Default::default(),
    });
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("界面 check"), "{}", a.grid.text());
    let out = a.state.resize((62, 25));
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("界面 check"), "{}", a.grid.text());
    let at = (0..a.grid.height())
        .find_map(|y| {
            (0..a.grid.width())
                .find(|&x| a.grid.cell(x, y).symbol == "界")
                .map(|x| (x, y))
        })
        .unwrap();
    // A wide character takes two cells. The word starts five cells later.
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            x: f32::from(at.0) + 5.5,
            y: f32::from(at.1) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    assert_eq!(
        a.state.window.panes[0].view().caret,
        (0, line.chars().count() - 5)
    );
    a.input(Input::Key {
        key: Key::End,
        mods: Mods {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("review");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("界面 review"), "{}", a.grid.text());
    press(&mut a, "[Approve]");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        answer.try_recv(),
        Ok(Decision::Approve(Some(line.replace("check", "review"))))
    );
}

/// Review plan over another file opens the plan with no complaint, its answers on a card in the
/// file's own part, over a pane under it, and who waits where the tabs stand, as on frames.
#[test]
fn a_state_windows_plan_card_stands_over_the_pane_under_its_file() {
    let (dir, mut core) = core_with(&[
        ("plan.md", "# Plan\n\nWrite the tests first.\n"),
        ("relay.rs", "fn relay() {}\n"),
    ]);
    (core.app_mut()).start_stand_in("Codex", "stty -echo; printf 'agent words'; sleep 30");
    let mut a = StateClient::attach(&mut core, (64, 40));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("agent words")
    });
    a.state.window.side.focused = false;
    a.press_tab("relay.rs");
    settle(&mut core, &mut [&mut a]);
    let _answer = offer(&mut core, dir.path());
    settle(&mut core, &mut [&mut a]);
    press(&mut a, "[Review plan]");
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    let row = |words: &str| {
        (text.lines().position(|l| l.contains(words))).unwrap_or_else(|| panic!("{words}: {text}"))
    };
    assert_eq!(row("is waiting on this plan"), 0, "{text}");
    assert!(row("Write the tests first.") < row("[Approve]"), "{text}");
    assert!(row("[Approve]") < row("agent words"), "{text}");
    assert!(!text.contains("Not something"), "{text}");
}

/// A window asks for a file's map before it knows the file reads as a page. None comes, and it
/// says nothing of it: Review plan said "Not something this server does".
#[test]
fn a_state_window_says_nothing_where_a_page_has_no_map() {
    let (_dir, mut core) = core_with(&[("plan.md", "# Plan\n\nWrite the tests first.\n")]);
    let mut a = StateClient::attach(&mut core, (118, 38));
    settle(&mut core, &mut [&mut a]);
    let id = a.state.replica.shell.tabs[0].id;
    settle_until(&mut core, &mut [&mut a], |c| {
        let text = c[0].grid.text();
        text.contains("Write the tests first.") && !text.contains("# Plan")
    });
    let ask = cellix_wire::state::Action::Map(36);
    let out = a.state.window.act_on(&a.state.replica, id, ask);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.said, None);
}
