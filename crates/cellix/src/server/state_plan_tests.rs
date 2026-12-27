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
    let seen = a.state.replica.shell.plan.clone().unwrap();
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
        let plan = window.state.replica.shell.plan.clone().unwrap();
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
