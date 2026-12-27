//! An approved plan's steps given out to the harness's roles, driven as a person would: roles
//! opened from Manage harness's Team, a plan that says which step waits on which sent for
//! review, the choice of subagents or a team on its bar, Approve, and stand-in agents taking
//! their steps and finishing them, as their hooks would say. Read off the drawn grid, what each
//! stand-in was typed, and what the agent that sent the plan was answered.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Decision, Request};
use cellix_input::Command;

use super::App;
use super::setup_tests::{
    Home, approved_with_roles, click, on_row, place, press, project, screen, unfold,
};

/// How long a test waits on a stand-in in a terminal, on a machine that may be busy.
const BACKGROUND: Duration = Duration::from_secs(30);

/// A stand-in for an agent: says it's up, then shows each line it's given, as an agent takes
/// a prompt, and keeps each in a file named as its session is, beside the project, for the
/// test to read whole (a screen's rows lose the space where a line wraps). Its hooks' words
/// are said by the test.
fn fake(typed: &Path) -> String {
    format!(
        "#!/bin/sh\ntyped='{}'/\"$CELLIX_NAME\"\nprintf 'fake agent up\\n'\n\
         printf 'fake agent up\\n' >> \"$typed\"\n\
         while IFS= read -r line; do printf 'got: %s\\n' \"$line\"; \
         printf '%s\\n' \"$line\" >> \"$typed\"; done\n",
        typed.display()
    )
}

/// A plan as an agent writes one: 1 and 3 wait on nothing, 2 on 1, 4 on 2 and 3.
const PLAN: &str = "# Plan: CSV export\n\n\
    People want their invoices in a spreadsheet.\n\n\
    ## Steps\n\n\
    1. Add the export in src/export.rs.\n\
    2. Write the tests for the export. After step 1.\n\
    3. Review the README's usage section for the export. Independent of the others.\n\
    4. Review the whole change. Depends on 2 and 3.\n";

/// The project's roles open in tabs, as their names: the lead, the reviewer and the tester.
struct Roles {
    lead: String,
    reviewer: String,
    tester: String,
}

/// An approved harness with its lead, reviewer and tester open in stand-ins, each having said
/// it's ready, and Manage harness closed again.
fn opened(dir: &Path, root: &Path) -> (App, Roles) {
    approved_with_roles(root);
    let mut app = App::new(root.to_path_buf(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    let typed = dir.join("typed");
    std::fs::create_dir_all(&typed).unwrap();
    let fake_agent = dir.join("fake-agent");
    crate::test_program::write_program(&fake_agent, fake(&typed)).unwrap();
    let fake = fake_agent;
    app.agent_program = Some(fake.display().to_string());
    app.team.quiet = Duration::from_millis(100);
    // The lead from its role, as a person opens it, then the reviewer and the tester from
    // Team, each by its Open in.
    app.run(Command::ManageProjectHarness);
    let lead_stem = crate::harness_revisions::summary(root)
        .and_then(|s| s.lead_stem)
        .unwrap();
    app.start_listed_role(&lead_stem, "claude", "You lead this project.");
    app.poll();
    for role in ["Reviewer", "Tester"] {
        let (x, y) = on_row(&screen(&app), role, "[Open in");
        click(&mut app, (x + 1, y));
    }
    let name = |app: &App, stem: &str| {
        let (_, serial, _) = (app.agents.team_tabs.iter())
            .find(|(s, _, _)| s == stem)
            .unwrap_or_else(|| panic!("no tab for {stem}"))
            .clone();
        let session = app.dock.sessions.iter().find(|s| s.serial() == serial);
        session.and_then(|s| s.called()).unwrap().to_string()
    };
    let roles = Roles {
        lead: name(&app, &lead_stem),
        reviewer: name(&app, "reviewer"),
        tester: name(&app, "tester"),
    };
    for who in [&roles.lead, &roles.reviewer, &roles.tester] {
        shows_in(&mut app, who, "fake agent up");
        says(&mut app, who, AgentState::Idle, "Ready");
    }
    press(&mut app, "[Close]");
    assert!(app.setup_page.is_none(), "Manage harness closed");
    (app, roles)
}

/// What the stand-in called `name` was typed, a line at a time, as it kept it.
fn lines_of(app: &App, name: &str) -> String {
    let typed = app.workspace.root().parent().unwrap().join("typed");
    std::fs::read_to_string(typed.join(name)).unwrap_or_default()
}

/// Waits for `want` in what the stand-in called `name` was typed.
fn shows_in(app: &mut App, name: &str, want: &str) {
    let deadline = Instant::now() + BACKGROUND;
    loop {
        app.poll();
        let text = lines_of(app, name);
        if text.contains(want) {
            return;
        }
        assert!(Instant::now() < deadline, "no {want:?} in {name}:\n{text}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Polls for `time`, and says `name` was never typed `unwanted`.
fn never_in(app: &mut App, name: &str, unwanted: &str, time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until {
        app.poll();
        let text = lines_of(app, name);
        assert!(!text.contains(unwanted), "{unwanted:?} in {name}:\n{text}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The words of `rows` rows from where `from` starts, from its column (less `back`) to the
/// page's edge, run together as a paragraph that wraps reads: what a value says over the rows
/// it takes, without the side pane beside it.
fn flowing(grid: &cellix_render::Grid, (from, back): (&str, u16), rows: u16) -> String {
    let (x, y) = place(grid, from);
    let x = x - back;
    // The page's edge: where Manage harness's foot ends, its Close or Give button.
    let edge = (0..grid.height())
        .filter_map(|r| {
            let text = grid.row_text(r);
            let at = text.find("[Close]").or_else(|| text.find("[Give]"))?;
            Some(text[..at].chars().count() + 9)
        })
        .next()
        .unwrap_or(usize::from(grid.width()));
    let mut words = Vec::new();
    for row in y..(y + rows).min(grid.height()) {
        let text: String = (grid.row_text(row).chars())
            .take(edge)
            .skip(usize::from(x))
            .collect();
        let text = text.trim();
        if !text.is_empty() {
            words.push(text.to_string());
        }
    }
    words.join(" ")
}

/// Presses `words` on the row that has `row`.
fn press_on_row(app: &mut App, row: &str, words: &str) {
    let grid = screen(app);
    let (_, y) = place(&grid, row);
    let text = grid.row_text(y);
    let at = text
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} isn't on the row of {row:?}: {text}"));
    let x = text[..at].chars().count() as u16;
    super::setup_tests::click(app, (x + 1, y));
}

/// What `name`'s hooks would say, as the agent its tab runs.
fn says(app: &mut App, name: &str, state: AgentState, detail: &str) {
    let index = app.member_index(name).expect("that agent");
    let kind = app.dock.sessions[index]
        .member
        .as_ref()
        .map_or("claude", |m| m.kind.as_str());
    let agent = crate::agents::display_name(kind).to_string();
    app.serve(Request::Agent(AgentEvent {
        session: format!("s-{name}"),
        agent,
        state,
        detail: detail.into(),
        folder: String::new(),
        pid: None,
        transcript: String::new(),
        name: name.into(),
        prompt: String::new(),
        by: None,
    }));
}

/// A turn of `name`'s, begun and finished, as its hooks say it.
fn turn(app: &mut App, name: &str) {
    says(app, name, AgentState::Working, "Working");
    app.poll();
    says(app, name, AgentState::Idle, "Done");
}

/// The plan, sent for review as `cellix plan` sends it: what the agent is answered comes here.
fn sent(app: &mut App, dir: &Path) -> Receiver<Decision> {
    let path = dir.join("plan.md");
    std::fs::write(&path, PLAN).unwrap();
    let (reply, decision) = channel();
    app.serve(Request::Plan { path, reply });
    decision
}

/// Waits until the status bar says `want`.
fn bar_says(app: &mut App, want: &str) {
    let deadline = Instant::now() + BACKGROUND;
    loop {
        app.poll();
        if app.message.borrow().contains(want) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the bar never said {want:?}: {}",
            app.message.borrow()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Approving a plan whose steps say which wait on which gives the ones that wait on nothing to
/// free roles at once, each to the role suited to it (the review to the Reviewer, the rest to
/// the Tester), and each that waits as what it waits on is done: never one step to two roles,
/// nor two steps to one. The agent that sent the plan is answered with what went where; the
/// bar says the two started together, in plain words; Manage harness shows which tab holds
/// which step; and the lead hears as each step finishes and what started next.
#[cfg(unix)]
#[test]
fn approving_a_plan_gives_its_independent_steps_to_free_roles_at_once() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, roles) = opened(dir.path(), &root);
    let decision = sent(&mut app, dir.path());
    // The bar says what approving does, before it's pressed.
    let text = screen(&app).text();
    for words in [
        "Approving starts steps 1 and 3 at once on free roles.",
        "Subagents",
        "Each role reports only to the lead.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    press(&mut app, "[Approve]");

    // The agent that sent it isn't left to do the steps too.
    let Ok(Decision::Handed(None, handed)) = decision.try_recv() else {
        panic!("not answered with what went where");
    };
    for words in [
        "run as subagents",
        &format!("step 1 with {} (Tester)", roles.tester),
        &format!("step 3 with {} (Reviewer)", roles.reviewer),
        "step 2 waits on 1",
        "step 4 waits on 2 and 3",
        "Steps 1 and 3 started together: they don't depend on each other.",
        "under way in other sessions, so doing one yourself would do it twice",
    ] {
        assert!(handed.contains(words), "{words:?} missing: {handed}");
    }
    assert!(
        app.message
            .borrow()
            .contains("Steps 1 and 3 started together: they don't depend on each other."),
        "{}",
        app.message.borrow()
    );
    // Each role is typed its own step, the plan kept where it can read it whole.
    shows_in(
        &mut app,
        &roles.tester,
        "Step 1 of the plan the person approved is yours",
    );
    shows_in(
        &mut app,
        &roles.reviewer,
        "Step 3 of the plan the person approved is yours",
    );
    shows_in(&mut app, &roles.tester, ".cellix/plans/001.md");
    shows_in(
        &mut app,
        &roles.reviewer,
        &format!("report only to the lead ({})", roles.lead),
    );
    never_in(
        &mut app,
        &roles.lead,
        "of the plan the person approved is yours",
        Duration::from_millis(300),
    );

    // Manage harness says which tab holds which step, and what started together.
    app.run(Command::ManageProjectHarness);
    app.poll();
    let grid = screen(&app);
    let (_, plan_row) = place(&grid, "Step 1 · Tester tab");
    // A step a row, in the plan's order.
    for (row, words) in [
        "Step 1 · Tester tab",
        "Step 2 · waits on 1",
        "Step 3 · Reviewer tab",
        "Step 4 · waits on 2 and 3",
    ]
    .into_iter()
    .enumerate()
    {
        let text = grid.row_text(plan_row + row as u16);
        assert!(text.contains(words), "{words:?} not on its row: {text}");
    }
    let shown = flowing(&grid, ("Step 1 · Tester tab", 0), 8);
    for words in [
        "Steps 1 and 3 started together: they don't depend on each other.",
        "Run as subagents: each role reports only to the lead.",
    ] {
        assert!(shown.contains(words), "{words:?} missing:\n{shown}");
    }
    // In Now, what's being done, on the Doing rows.
    let (_, now) = place(&grid, "NOW");
    let (_, team) = place(&grid, "TEAM");
    assert!(
        now < plan_row && plan_row < team,
        "in Now:\n{}",
        grid.text()
    );
    assert!(grid.row_text(plan_row).contains("Doing"), "under Doing");
    // State says the steps are being worked on, not that nothing is.
    assert!(grid.text().contains("Working"), "{}", grid.text());
    unfold(&mut app);
    let grid = screen(&app);
    let state = grid.row_text(place(&grid, "State").1);
    assert!(state.contains("Working on steps 1 and 3"), "{state}");

    // Step 1 done: step 2, about tests, goes to the Tester, now free, and not to the
    // Reviewer, still on step 3; the lead hears both in one note.
    turn(&mut app, &roles.tester);
    shows_in(
        &mut app,
        &roles.tester,
        "Step 2 of the plan the person approved is yours",
    );
    shows_in(&mut app, &roles.lead, "Plan steps: Step 1 is done");
    shows_in(
        &mut app,
        &roles.lead,
        &format!("Gave step 2 to {} (Tester)", roles.tester),
    );
    shows_in(
        &mut app,
        &roles.lead,
        &format!("cellix agent read {}", roles.tester),
    );
    bar_says(&mut app, "Step 1 is done in the Tester tab.");
    never_in(
        &mut app,
        &roles.reviewer,
        "Step 2 of the plan",
        Duration::from_millis(300),
    );

    // Step 4 waits on 2 and 3: with only 3 done, nothing more goes out.
    turn(&mut app, &roles.reviewer);
    shows_in(&mut app, &roles.lead, "Step 3 is done");
    never_in(
        &mut app,
        &roles.reviewer,
        "Step 4 of the plan",
        Duration::from_millis(500),
    );
    // Both done: the review goes to the Reviewer.
    turn(&mut app, &roles.tester);
    shows_in(
        &mut app,
        &roles.reviewer,
        "Step 4 of the plan the person approved is yours",
    );
    never_in(
        &mut app,
        &roles.tester,
        "Step 4 of the plan",
        Duration::from_millis(300),
    );
    turn(&mut app, &roles.reviewer);
    shows_in(&mut app, &roles.lead, "All 4 steps of the plan are done");
    bar_says(&mut app, "All 4 steps of the plan are done.");
    // Each step went to one role, once.
    let tester = lines_of(&app, &roles.tester);
    let reviewer = lines_of(&app, &roles.reviewer);
    for (words, text) in [
        ("Step 1 of the plan", &tester),
        ("Step 2 of the plan", &tester),
        ("Step 3 of the plan", &reviewer),
        ("Step 4 of the plan", &reviewer),
    ] {
        assert_eq!(text.matches(words).count(), 1, "{words:?}:\n{text}");
    }
    app.poll();
    let text = screen(&app).text();
    assert!(text.contains("All 4 steps done"), "{text}");
}

/// A role that closes while it holds a step gives the step back: it goes to the next free role
/// rather than wait on a tab that's gone, and the lead hears so.
#[cfg(unix)]
#[test]
fn a_step_whose_role_closes_goes_to_the_next_free_role() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, roles) = opened(dir.path(), &root);
    // Two general steps that wait on nothing, and the Tester busy elsewhere: both can't start.
    let plan = "1. Add the export. Independent.\n2. Add the import. Independent.\n";
    let path = dir.path().join("plan.md");
    std::fs::write(&path, plan).unwrap();
    let (reply, _decision) = channel();
    app.serve(Request::Plan { path, reply });
    says(&mut app, &roles.tester, AgentState::Working, "Working");
    press(&mut app, "[Approve]");
    shows_in(
        &mut app,
        &roles.reviewer,
        "Step 1 of the plan the person approved is yours",
    );
    // Held once its words are in, Enter and all.
    let deadline = Instant::now() + BACKGROUND;
    while !matches!(
        app.fanout.runs[0].run.states[0],
        crate::fanout::State::Held { .. }
    ) {
        assert!(Instant::now() < deadline, "the reviewer never took step 1");
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    // The reviewer's tab closes before it's done: step 1 waits for the Tester, now free.
    let index = app.member_index(&roles.reviewer).unwrap();
    app.dock.sessions[index].stop();
    let deadline = Instant::now() + BACKGROUND;
    while app
        .member_index(&roles.reviewer)
        .is_some_and(|i| !app.dock.sessions[i].exited)
    {
        assert!(Instant::now() < deadline, "the reviewer never ended");
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    says(&mut app, &roles.tester, AgentState::Idle, "Done");
    shows_in(
        &mut app,
        &roles.tester,
        "Step 1 of the plan the person approved is yours",
    );
    shows_in(
        &mut app,
        &roles.lead,
        &format!("{} closed while it held step 1", roles.reviewer),
    );
    never_in(
        &mut app,
        &roles.tester,
        "Step 2 of the plan",
        Duration::from_millis(300),
    );
}

/// A piece of work runs as subagents, each role reporting only to the lead, or as a team, whose
/// roles message each other; subagents unless the person picks a team. The plan bar offers the
/// choice with a line saying what it changes, and each role is told what was chosen, a team's
/// roles each other's names; a role that joins a team's plan later is named to those on it.
/// Give's question in Manage harness offers the same choice, its line saying what it changes.
#[cfg(unix)]
#[test]
fn a_piece_of_work_runs_as_subagents_or_as_a_team_and_each_role_is_told_so() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, roles) = opened(dir.path(), &root);
    let decision = sent(&mut app, dir.path());
    let text = screen(&app).text();
    assert!(
        text.contains("Each role reports only to the lead."),
        "{text}"
    );
    // Team picked on the bar: its line says what that changes.
    press_on_row(&mut app, "Subagents", "Team");
    let text = screen(&app).text();
    assert!(
        text.contains("Roles message each other directly."),
        "{text}"
    );
    assert!(
        !text.contains("Each role reports only to the lead."),
        "{text}"
    );
    press(&mut app, "[Approve]");
    let Ok(Decision::Handed(_, handed)) = decision.try_recv() else {
        panic!("not answered with what went where");
    };
    assert!(handed.contains("run as a team"), "{handed}");
    // Each is told who holds the other step, by name, to message them.
    shows_in(
        &mut app,
        &roles.tester,
        &format!(
            "Run as a team: step 3 is with {} (Reviewer).",
            roles.reviewer
        ),
    );
    shows_in(
        &mut app,
        &roles.reviewer,
        &format!("Run as a team: step 1 is with {} (Tester).", roles.tester),
    );
    shows_in(&mut app, &roles.tester, "cellix agent send NAME");
    never_in(
        &mut app,
        &roles.tester,
        "report only to the lead",
        Duration::from_millis(200),
    );
    // Step 2 starts with the Tester: the Reviewer, still on 3, hears who joined.
    turn(&mut app, &roles.tester);
    shows_in(
        &mut app,
        &roles.tester,
        "Step 2 of the plan the person approved is yours",
    );
    shows_in(
        &mut app,
        &roles.reviewer,
        &format!("step 2 started with {} (Tester)", roles.tester),
    );
    // Manage harness says how this plan's roles work.
    app.run(Command::ManageProjectHarness);
    app.poll();
    let shown = flowing(&screen(&app), ("Steps 1 and 3 started together", 0), 3);
    assert!(
        shown.contains("Run as a team: the roles message each other directly."),
        "{shown}"
    );
    // The next plan starts from subagents again.
    let _next = sent(&mut app, dir.path());
    assert_eq!(app.fanout.mode, crate::fanout::Mode::Subagents);
}

/// Give's question offers subagents or a team, subagents first, in the place of the box for
/// why, and says what the choice changes for the tab that takes the work.
#[cfg(unix)]
#[test]
fn assign_asks_whether_its_work_runs_as_subagents_or_a_team() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, _roles) = opened(dir.path(), &root);
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = history.head().unwrap().to_string();
    let task =
        cellix_review::todos::add(&root, "Calibrate the scale", "you", "you", None, "").unwrap();
    crate::harness_revisions::pin(&root, &task, &revision).unwrap();
    {
        use crate::harness_revisions::leadership::{self, Action, Request};
        let read = crate::harness_revisions::manage::read(&root).unwrap();
        leadership::record(
            &root,
            Request {
                expected_sequence: read.sequence,
                approved_revision: revision.clone(),
                request_id: "test-lead".into(),
                action: Action::Transfer {
                    provider: "claude".into(),
                },
                reason: "The test's lead".into(),
            },
        )
        .unwrap();
    }
    app.run(Command::ManageProjectHarness);
    app.poll();
    press(&mut app, "[Give to");
    let text = screen(&app).text();
    for words in ["Give “Calibrate the scale”", "Run as", "Subagents", "Team"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    let shown = flowing(&screen(&app), ("Give “Calibrate the scale”", 2), 5);
    assert!(shown.contains("As subagents:"), "{shown}");
    assert!(shown.contains("reports only to"), "{shown}");
    let (_, question) = place(&screen(&app), "Give “Calibrate the scale”");
    let (_, choice) = place(&screen(&app), "Run as");
    assert!(choice > question, "under the question");
    press_on_row(&mut app, "Subagents", "Team");
    assert_eq!(
        app.setup_page.as_ref().unwrap().give_as,
        crate::fanout::Mode::Team
    );
    let shown = flowing(&screen(&app), ("Give “Calibrate the scale”", 2), 5);
    assert!(
        shown.contains("As a team: the roles open here message each other directly."),
        "{shown}"
    );
    assert!(!shown.contains("As subagents:"), "{shown}");
}

/// What the session given work is told of how it runs, as the person chose: as subagents,
/// a role given work tells the lead when it's done and messages no other role, and the lead
/// hearing it hands parts on to subagents that report only to it; as a team, the other roles
/// open here, and the lead, are named to it to message each other. (The real binary's
/// `a_pinned_to_do_is_given_to_the_lead_from_manage_harness` sees a team's words typed into the
/// lead's tab.)
#[test]
fn the_lead_is_told_how_assigned_work_runs() {
    use crate::fanout::Mode;
    let _home = Home::new();
    let (dir, root) = project();
    let (app, roles) = opened(dir.path(), &root);
    let (lead, tester) = (roles.lead.as_str(), roles.tester.as_str());
    let told = app.assigned_how(Mode::Subagents, (lead, tester));
    let words = format!("tell {lead} when it's done, with `cellix agent send {lead}");
    assert!(told.contains(&words), "{told}");
    assert!(told.contains("don't message the other roles"), "{told}");
    let told = app.assigned_how(Mode::Subagents, (lead, lead));
    assert!(
        told.contains("If you hand parts of it on, the person chose subagents for it: each reports only to you"),
        "{told}"
    );
    let told = app.assigned_how(Mode::Team, (lead, tester));
    for words in [
        "The person chose a team for it: you and ",
        lead,
        roles.reviewer.as_str(),
        "message each other directly",
    ] {
        assert!(told.contains(words), "{words:?} missing: {told}");
    }
    assert!(!told.contains(&format!("you and {tester}")), "{told}");
    assert!(!told.contains(&format!(", {tester}")), "{told}");
}

/// The state window chooses a team and approves through its command palette.
/// Both workers receive real instructions, including who waits on whom.
#[cfg(unix)]
#[test]
fn the_state_plan_bar_starts_only_independent_steps_on_the_chosen_team() {
    use crate::server::state_harness::{Input, Key, Mods, StateClient, press_word, settle};
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, roles) = opened(dir.path(), &root);
    let decision = sent(&mut app, dir.path());
    let mut core = crate::server::Core::new(app, None);
    let mut window = StateClient::attach(&mut core, (150, 60));
    settle(&mut core, &mut [&mut window]);
    let screen = window.grid.text();
    assert!(
        screen.contains("Approving starts steps 1 and 3"),
        "{screen}"
    );
    press_word(&mut window, "[Team]");
    settle(&mut core, &mut [&mut window]);
    assert!(
        window
            .grid
            .text()
            .contains("Roles message each other directly.")
    );
    window.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    window.typed("Approve Plan");
    window.key(Key::Enter, false);
    settle(&mut core, &mut [&mut window]);
    let Ok(Decision::Handed(None, handed)) = decision.try_recv() else {
        panic!("no handoff after approval: {}", window.grid.text());
    };
    for words in [
        "run as a team",
        "step 2 waits on 1",
        "step 4 waits on 2 and 3",
    ] {
        assert!(handed.contains(words), "{handed}");
    }
    for (role, n) in [(&roles.tester, 1), (&roles.reviewer, 3)] {
        shows_in(
            core.app_mut(),
            role,
            &format!("Step {n} of the plan the person approved is yours"),
        );
        let lines = lines_of(core.app(), role);
        assert!(
            !lines.contains("Step 2 of the plan") && !lines.contains("Step 4 of the plan"),
            "{lines}"
        );
    }
    let out = window
        .state
        .window
        .command(
            &mut window.state.replica,
            Command::ManageProjectHarness,
            &cellix_render::CellMeasure,
        )
        .unwrap();
    window.out(out);
    settle(&mut core, &mut [&mut window]);
    let manage = window.grid.text();
    for phrase in [
        "Step 1 · Tester tab",
        "Step 3 · Reviewer tab",
        "started together",
    ] {
        assert!(manage.contains(phrase), "{phrase:?} absent: {manage}");
    }
    for role in ["Reviewer", "Tester"] {
        assert!(
            manage
                .lines()
                .any(|line| line.contains(role) && line.contains("working")),
            "{manage}"
        );
    }
}
