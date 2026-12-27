//! Setup driven through the same command, input and wire as a state window.
use super::state_harness::*;
use super::*;
use cellix_input::Command;
use cellix_render::CellMeasure;
use cellix_wire::setup::{Field, Gesture, Hit, Press, Step};
use cellix_wire::state::{Action, Outcome, SETUP};

fn open(client: &mut StateClient) {
    let out = client
        .state
        .window
        .command(
            &mut client.state.replica,
            Command::SetupProjectHarness,
            &CellMeasure,
        )
        .expect("setup offered");
    client.out(out);
}

use super::state_harness::press_word as press;

#[test]
fn setup_keeps_early_typing_and_the_two_windows_answers_out_of_each_others_files() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (150, 54));
    let mut b = StateClient::attach(&mut core, (72, 54));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.kinds.iter().any(|k| k == "Setup"));
    let id = a.state.window.active().unwrap();
    open(&mut a);
    a.input(Input::Text("Check calibration".into()));
    open(&mut b);
    b.typed("Check readings");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Check calibration"),
        "{}",
        a.grid.text()
    );
    assert!(
        b.grid.text().contains("Check readings"),
        "{}",
        b.grid.text()
    );
    assert!(!b.grid.text().contains("Check calibration"));
    assert!(b.state.window.layout().tree.is_none());
    assert!(a.state.window.layout().tree.is_some());
    let out = a.state.window.act_on(
        &a.state.replica,
        id,
        Action::Edit {
            at: 0,
            remove: 0,
            insert: "hidden".into(),
        },
    );
    a.out(out);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.replies.iter().any(|r| r.outcome == Outcome::Rejected));
    press(&mut a, "Next");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Who leads"),
        "{} {:?}",
        a.grid.text(),
        a.replies
    );
    press(&mut a, "Codex");
    press(&mut a, "Single lead");
    press(&mut a, "Next");
    settle(&mut core, &mut [&mut a, &mut b]);
    let page = &a.state.replica.setup.as_ref().unwrap().shown;
    assert_eq!(page.step, Step::Review, "{} {:?}", a.grid.text(), a.replies);
    assert_eq!(page.objective, "Check calibration");
    assert_eq!(page.workflow, "single-lead");
    assert_eq!(page.lead.as_deref(), Some("codex"));
    assert!(b.grid.text().contains("Check readings"));
    b.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        b.state.replica.setup.as_ref().unwrap().shown.objective,
        "Check readings"
    );
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.setup.is_none());
    assert!(b.grid.text().contains("Who leads"));
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
    assert_eq!(a.frames + b.frames, 0);
}

#[test]
fn setup_refuses_a_control_that_was_never_offered_and_a_press_from_a_closed_draft() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (128, 50));
    settle(&mut core, &mut [&mut client]);
    open(&mut client);
    settle(&mut core, &mut [&mut client]);
    let first = client.state.replica.setup.as_ref().unwrap().revision;
    let send = |client: &mut StateClient, hit| {
        let action = Action::Setup(Box::new(Press {
            edits: vec![(Field::Objective, "wrong draft".into())],
            gesture: Gesture::Press(hit),
        }));
        let mut out = client
            .state
            .window
            .act_on(&client.state.replica, SETUP, action);
        let Out::Send(ClientMsg::Act(act)) = &mut out[0] else {
            unreachable!()
        };
        act.revision = first;
        client.out(out);
    };
    send(&mut client, Hit::Approve);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(
        client
            .state
            .replica
            .setup
            .as_ref()
            .unwrap()
            .shown
            .objective
            .is_empty()
    );
    client.key(Key::Esc, false);
    settle(&mut core, &mut [&mut client]);
    open(&mut client);
    settle(&mut core, &mut [&mut client]);
    send(&mut client, Hit::Next);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.replies.last().unwrap().outcome, Outcome::Conflict);
    let shown = &client.state.replica.setup.as_ref().unwrap().shown;
    assert_eq!(shown.step, Step::Outcome);
    assert!(shown.objective.is_empty());
}

#[cfg(unix)]
#[test]
fn the_state_manage_give_menu_offers_the_approved_harness_and_requires_a_running_lead() {
    use crate::{harness, harness_revisions as revisions};
    let _home = crate::app::setup_tests::Home::new();
    let (_dir, root) = crate::app::setup_tests::project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
    let task =
        cellix_review::todos::add(&root, "Calibrate the scale", "you", "you", None, "").unwrap();
    revisions::pin(&root, &task, &revision).unwrap();
    let mut core = Core::new(App::new(root.clone(), (150, 60)), None);
    let mut client = StateClient::attach(&mut core, (150, 60));
    settle(&mut core, &mut [&mut client]);
    let out = client
        .state
        .window
        .command(
            &mut client.state.replica,
            Command::ManageProjectHarness,
            &CellMeasure,
        )
        .unwrap();
    client.out(out);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("Calibrate the scale"),
        "{}",
        client.grid.text()
    );
    press(&mut client, "▾]");
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("picks the role"),
        "{} {:?}",
        client.grid.text(),
        client.replies
    );
    press(&mut client, "picks the role");
    settle(&mut core, &mut [&mut client]);
    assert!(client.state.window.menu.is_none());
    let shown = &client.state.replica.setup.as_ref().unwrap().shown;
    assert!(
        shown.ask.is_none()
            && shown
                .work_note
                .as_ref()
                .is_some_and(|(why, problem)| *problem && why.contains("Start the lead first")),
        "{} {:?}",
        client.grid.text(),
        client.replies
    );
    assert!(client.replies.is_empty(), "{:?}", client.replies);
}

#[cfg(unix)]
#[test]
fn setting_aside_an_approval_waits_for_the_question_in_this_state_window() {
    use crate::{harness, harness_revisions as revisions};
    let _home = crate::app::setup_tests::Home::new();
    let (_dir, root) = crate::app::setup_tests::project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = revisions::History::read(&root).unwrap();
    crate::harness_setup::activate(&root, &history, proposal).unwrap();
    revisions::as_after_a_restart(&root);
    let mut core = Core::new(App::new(root.clone(), (150, 60)), None);
    let mut client = StateClient::attach(&mut core, (150, 60));
    settle(&mut core, &mut [&mut client]);
    open(&mut client);
    settle(&mut core, &mut [&mut client]);
    press(&mut client, "Set aside old approval");
    settle(&mut core, &mut [&mut client]);
    assert!(
        client
            .grid
            .text()
            .contains("Set aside the old approval for"),
        "{}",
        client.grid.text()
    );
    client.state.window.unseen();
    let before = client.state.replica.through;
    press(&mut client, "[Set aside]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        before, client.state.replica.through,
        "no press sent before the question was presented"
    );
    assert!(revisions::refusal(&root).is_some());
    // StateClient::draw has now presented the question for QUESTION_WAIT.
    press(&mut client, "[Set aside]");
    settle(&mut core, &mut [&mut client]);
    assert!(
        revisions::refusal(&root).is_none(),
        "{} {:?}",
        client.grid.text(),
        client.replies
    );
    revisions::as_before_a_restart();
}

#[cfg(unix)]
#[test]
fn managing_a_role_links_and_opens_its_agent_in_only_the_window_that_asked() {
    let _home = crate::app::setup_tests::Home::new();
    let (_dir, root) = crate::app::setup_tests::project();
    crate::app::setup_tests::approved_with_roles(&root);
    let mut core = Core::new(App::new(root, (180, 60)), None);
    core.app_mut()
        .start_stand_in("Terminal", "echo OTHER_SCREEN; exec cat");
    core.app_mut()
        .start_stand_in("Codex", "echo CODEX_SCREEN; exec cat");
    let session = &mut core.app_mut().dock_for_test().sessions[1];
    let id = session.object;
    session.member = Some(crate::hold::Member {
        name: "helper".into(),
        kind: "codex".into(),
        ..Default::default()
    });
    let mut client = StateClient::attach(&mut core, (180, 60));
    let mut other = StateClient::attach(&mut core, (140, 48));
    settle(&mut core, &mut [&mut client, &mut other]);
    let other_tab = other.state.window.side.active;
    let out = client
        .state
        .window
        .command(
            &mut client.state.replica,
            Command::ManageProjectHarness,
            &CellMeasure,
        )
        .unwrap();
    client.out(out);
    settle(&mut core, &mut [&mut client, &mut other]);
    press(&mut client, "Link an agent");
    settle(&mut core, &mut [&mut client, &mut other]);
    let menu = client.state.window.menu.as_ref().expect("agent menu");
    let layout = client.state.window.layout();
    assert!(
        menu.area().right() <= layout.tabs.right(),
        "agent menu over the terminal"
    );
    press(&mut client, "started by you");
    settle(&mut core, &mut [&mut client, &mut other]);
    assert!(
        client.grid.text().contains("[Unlink]"),
        "{} {:?}",
        client.grid.text(),
        client.replies
    );
    client.state.window.side.put_away();
    settle(&mut core, &mut [&mut client, &mut other]);
    press(&mut client, "[Open]");
    settle_until(&mut core, &mut [&mut client, &mut other], |clients| {
        text_of(&clients[0].grid).contains("CODEX_SCREEN")
    });
    assert_eq!(client.state.window.side.active, Some(id));
    assert!(client.state.window.side.focused);
    assert_eq!(other.state.window.side.active, other_tab);
    assert!(other.state.replica.setup.is_none());

    // A linked agent must also come back over a different side tab (#437).
    super::state_ports_tests::toggle(&mut client);
    settle(&mut core, &mut [&mut client, &mut other]);
    assert!(client.grid.text().contains("No ports yet"));
    assert!(!client.grid.text().contains("CODEX_SCREEN"));
    press(&mut client, "[Open]");
    settle_until(&mut core, &mut [&mut client, &mut other], |clients| {
        text_of(&clients[0].grid).contains("CODEX_SCREEN")
    });
    assert!(client.state.window.side.focused);
    assert!(!client.grid.text().contains("No ports yet"));
    assert_eq!(other.state.window.side.active, other_tab);
}
