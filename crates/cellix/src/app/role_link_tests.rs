//! A harness role an agent starts is that role wherever Cellix shows roles, whoever started it
//! (#198): the lead asked to start the harness starts its roles with `cellix agent run --role`,
//! and Manage harness's Team, its Open and Give then know each one, as they know the roles
//! Team opened itself. Driven as an agent and a person would: calls from the lead's session,
//! presses on the page, read off the drawn grid and what each stand-in was typed.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use cellix_agent::team::{Answer, Asked, Call, Caller, code};
use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::Command;

use super::App;
use super::setup_tests::{Home, approved_with_roles, click, on_row, place, project, screen};

/// How long a test waits on a stand-in in a terminal, on a machine that may be busy.
const BACKGROUND: Duration = Duration::from_secs(30);

/// A stand-in for an agent that says it's up, then keeps each line it's typed in a file named
/// as its session is, for the test to read whole.
fn fake(typed: &Path) -> String {
    format!(
        "#!/bin/sh\ntyped='{}'/\"$CELLIX_NAME\"\nprintf 'fake agent up\\n'\n\
         printf 'fake agent up\\n' >> \"$typed\"\n\
         while IFS= read -r line; do printf 'got: %s\\n' \"$line\"; \
         printf '%s\\n' \"$line\" >> \"$typed\"; done\n",
        typed.display()
    )
}

/// An approved harness with a lead and a reviewer, its lead open in a stand-in as the person
/// opens it, ready; the lead's session as `cellix agent` calls from it say, and its role's
/// file name.
fn with_lead(dir: &Path, root: &Path) -> (App, Caller, String) {
    use std::os::unix::fs::PermissionsExt;
    approved_with_roles(root);
    let mut app = App::new(root.to_path_buf(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    let typed = dir.join("typed");
    std::fs::create_dir_all(&typed).unwrap();
    let program = dir.join("fake-agent");
    std::fs::write(&program, fake(&typed)).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.agent_program = Some(program.display().to_string());
    app.team.quiet = Duration::from_millis(100);
    app.team.always = true;
    let lead_stem = crate::harness_revisions::summary(root)
        .and_then(|s| s.lead_stem)
        .unwrap();
    app.start_listed_role(&lead_stem, "claude", "You lead this project.");
    app.poll();
    let lead = app
        .dock
        .sessions
        .last()
        .unwrap()
        .called()
        .unwrap()
        .to_string();
    shows_in(&mut app, &lead, "fake agent up");
    says(&mut app, &lead, AgentState::Idle, "Ready");
    let caller = Caller {
        name: Some(lead),
        held: None,
        agent: true,
    };
    (app, caller, lead_stem)
}

fn call(app: &mut App, from: &Caller, call: Call) -> Receiver<String> {
    let (reply, answered) = channel();
    let asked = Asked {
        from: from.clone(),
        call,
    };
    app.serve(Request::Team { asked, reply });
    answered
}

fn answered(app: &mut App, said: &Receiver<String>) -> Answer {
    let deadline = Instant::now() + BACKGROUND;
    loop {
        if let Ok(line) = said.try_recv() {
            return serde_json::from_str(&line).unwrap();
        }
        assert!(Instant::now() < deadline, "no answer came");
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `cellix agent run [--role role] codex`, from the project's folder.
fn run(app: &App, role: Option<&str>) -> Call {
    Call::Run {
        name: None,
        cwd: app.workspace.root().display().to_string(),
        program: vec!["codex".into()],
        task: None,
        task_arg: false,
        outlive_parent: false,
        env: Vec::new(),
        role: role.map(str::to_string),
    }
}

/// Starts an agent as `from` asks and waits until it's up and has been answered for; its
/// name, and the answer.
fn started(app: &mut App, from: &Caller, role: Option<&str>) -> (String, Answer) {
    let before = app.dock.sessions.len();
    let asked = call(app, from, run(app, role));
    let deadline = Instant::now() + BACKGROUND;
    while app.dock.sessions.len() == before {
        assert!(Instant::now() < deadline, "nothing started");
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    let name = app
        .dock
        .sessions
        .last()
        .unwrap()
        .called()
        .unwrap()
        .to_string();
    shows_in(app, &name, "fake agent up");
    says(app, &name, AgentState::Idle, "Ready");
    let answer = answered(app, &asked);
    assert_eq!(answer.code, code::OK, "{answer:?}");
    (name, answer)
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

/// `cellix agent role name role`, or `--none`, from `from`: its answer.
fn say_role(app: &mut App, from: &Caller, name: String, role: Option<String>) -> Answer {
    let asked = call(app, from, Call::Role { name, role });
    answered(app, &asked)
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

/// The text of Team's row for `role` on Manage harness, opened afresh.
fn team_row(app: &mut App, role: &str) -> String {
    app.setup_page = None;
    app.run(Command::ManageProjectHarness);
    app.poll();
    let grid = screen(app);
    let (_, y) = place(&grid, "TEAM");
    let row = (y..grid.height())
        .find(|r| grid.row_text(*r).contains(role))
        .unwrap_or_else(|| panic!("no {role:?} in Team:\n{}", grid.text()));
    grid.row_text(row)
}

/// What Give's menu says of the role called `title`, for a to-do.
fn give_note(app: &App, title: &str) -> String {
    let root = app.workspace.root();
    let task = cellix_review::todos::add(root, "Check the export", "you", "you", None, "").unwrap();
    let items = app.give_items(&crate::give::Giving::Todo(task));
    let item = (items.iter())
        .find(|i| i.label == title)
        .unwrap_or_else(|| panic!("no {title:?} in Give"));
    item.keys.unwrap_or("").to_string()
}

/// The person's report (#198): the lead, asked to start the harness, starts its reviewer
/// itself, and the reviewer wasn't linked to the page. Started with `--role`, it's the
/// Reviewer: given its role's words, shown on Team's row with its state and an Open that shows
/// it, offered by Give, and a second one started as the reviewer is said to be there, with
/// which of the two Give picks.
#[test]
fn a_role_the_lead_starts_is_that_role_on_the_page_open_and_in_give() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, lead, _) = with_lead(dir.path(), &root);
    let before = team_row(&mut app, "Reviewer");
    assert!(before.contains("[Open in"), "not open yet: {before}");

    let (reviewer, answer) = started(&mut app, &lead, Some("reviewer"));
    assert!(answer.out.get("note").is_none(), "{answer:?}");
    // Its role's words, as Team's Open gives them, with no task of the lead's own.
    shows_in(&mut app, &reviewer, "Work reaches you three ways");
    let index = app.member_index(&reviewer).unwrap();
    let member = app.dock.sessions[index].member.clone().unwrap();
    assert_eq!(member.role.as_deref(), Some("reviewer"));
    assert_eq!(member.parent.as_deref(), lead.name.as_deref());

    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains("free") && row.contains("[Open]"), "{row}");
    let shown = app.dock.session_label(index);
    assert!(row.contains(&shown) && !row.contains("[Open in"), "{row}");
    let (x, y) = on_row(&screen(&app), "Reviewer", "[Open]");
    click(&mut app, (x + 1, y));
    assert_eq!(app.dock.active, Some(index), "Open shows the reviewer");
    assert!(app.dock.open);

    assert_eq!(give_note(&app, "Reviewer"), "free");
    let row = team_row(&mut app, "Reviewer");
    assert!(!row.contains("agents"), "one reviewer: {row}");

    // Started twice: both are the reviewer, and the page says which Give picks.
    let (second, _) = started(&mut app, &lead, Some("reviewer"));
    // Each as the person knows it, by its tab.
    let label = app.dock.session_label(app.member_index(&second).unwrap());
    let row = team_row(&mut app, "Reviewer");
    assert!(
        row.contains(&format!("2 agents · Give picks {label}")),
        "{row}"
    );
    assert_eq!(app.role_sessions("reviewer").len(), 2);
    assert_eq!(app.role_tab("reviewer", false), app.member_index(&second));
}

/// A lead that starts a role without saying which is told, on that same call, the harness's
/// roles and how to say it; the agent starts all the same, unlinked, and once the lead says
/// which it is, the page shows it. A role the harness hasn't is refused, naming those it has.
#[test]
fn an_agent_started_without_its_role_is_told_the_roles_and_can_say_it_after() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, lead, _) = with_lead(dir.path(), &root);
    let (helper, answer) = started(&mut app, &lead, None);
    let note = answer.out["note"].as_str().unwrap_or_default().to_string();
    assert!(
        note.contains("harness has roles: reviewer")
            && note.contains(&format!("cellix agent role {helper} ROLE")),
        "{answer:?}"
    );
    let row = team_row(&mut app, "Reviewer");
    assert!(
        row.contains("[Open in"),
        "unlinked, by name or otherwise: {row}"
    );

    let said = say_role(&mut app, &lead, helper.clone(), Some("auditor".into()));
    assert_eq!(said.code, code::USAGE, "{said:?}");
    assert!(said.error.contains("its roles are reviewer"), "{said:?}");

    let said = say_role(&mut app, &lead, helper.clone(), Some("reviewer".into()));
    assert_eq!(said.code, code::OK, "{said:?}");
    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains("[Open]") && row.contains("free"), "{row}");

    // Said to be none again, it's unlinked.
    let said = say_role(&mut app, &lead, helper.clone(), None);
    assert_eq!(said.code, code::OK, "{said:?}");
    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains("[Open in"), "{row}");
}

/// The role is a label for the page and Give, never a right (#198): no agent can be named the
/// lead's role, by `--role` or after, and one whose record says it anyway is no lead: the
/// page's lead is still the one Cellix or the person started, and with that one gone, none.
#[test]
fn naming_the_leads_role_gives_an_agent_none_of_the_leads_part() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, lead, lead_stem) = with_lead(dir.path(), &root);
    let asked = run(&app, Some(&lead_stem));
    let asked = call(&mut app, &lead, asked);
    let refused = answered(&mut app, &asked);
    assert_eq!(refused.code, code::USAGE, "{refused:?}");
    assert!(refused.error.contains("only Cellix starts"), "{refused:?}");

    let (helper, _) = started(&mut app, &lead, None);
    let asked = call(
        &mut app,
        &lead,
        Call::Role {
            name: helper.clone(),
            role: Some(lead_stem.clone()),
        },
    );
    let refused = answered(&mut app, &asked);
    assert_eq!(refused.code, code::USAGE, "{refused:?}");

    // A record that names the lead's role all the same, as a hand-edited one could.
    let helper_at = app.member_index(&helper).unwrap();
    if let Some(member) = &mut app.dock.sessions[helper_at].member {
        member.role = Some(lead_stem.clone());
    }
    let lead_at = app.member_index(lead.name.as_deref().unwrap()).unwrap();
    assert_eq!(app.role_tab(&lead_stem, true), Some(lead_at));
    app.dock.sessions[lead_at].exited = true;
    assert_eq!(app.role_tab(&lead_stem, true), None, "no lead by a label");
    let row = team_row(&mut app, "Project lead");
    assert!(row.contains("not started"), "{row}");
}

/// A lead approved before #198, whose role file says nothing of `--role`, is told it as its
/// session starts, with no approval again: the words are its first turn's, not its file's, so
/// the file approval wrote stays as it was, and taking the harness off still knows it.
#[test]
fn a_lead_approved_before_is_told_to_start_roles_by_their_name() {
    let _home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = history.head().unwrap().to_string();
    let summary = crate::harness_revisions::summary(&root).unwrap();
    let file = root.join(format!(".cellix/roles/{}.md", summary.lead_stem.unwrap()));
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(
        !written.contains("--role"),
        "the file is as 0.39.2 wrote it"
    );
    let first = crate::harness_revisions::roles::first_turn(&root, &revision).unwrap();
    assert!(
        first.contains("`cellix agent run --role reviewer claude`")
            && first.contains("Its roles: reviewer."),
        "{first}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), written);
    let unchanged = crate::harness_revisions::roles::unchanged(&root, &history);
    assert!(unchanged.contains(&file), "still approval's own file");
}

/// The row of the open menu that has `words`, and where `name` is on it.
fn menu_row(app: &App, words: &str, name: &str) -> (u16, u16) {
    let grid = screen(app);
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains(words))
        .unwrap_or_else(|| panic!("no {words:?} in the menu:\n{}", grid.text()));
    let text = grid.row_text(y);
    let at = text
        .find(name)
        .unwrap_or_else(|| panic!("no {name:?}: {text}"));
    (text[..at].chars().count() as u16, y)
}

/// What the last press on Team came to.
fn team_said(app: &App) -> String {
    let page = app.setup_page.as_ref().unwrap();
    page.team_note
        .as_ref()
        .map_or_else(String::new, |(said, _)| said.clone())
}

/// Link an agent… (#198, the board approved 22 December): a harness role nobody is offers it
/// while an agent here other than the lead runs, and its menu lists only agents a press
/// links: not the lead, and each with what it's doing and who started it, or the role it is
/// now. Picked, the agent is that role, on the page and in its record; Unlink takes the label
/// off while it runs on. One Team opened as the Tester moves, with no unlinking first.
#[test]
fn link_an_agent_names_a_roles_agent_from_the_page_and_unlink_takes_it_off() {
    let _home = Home::new();
    let (dir, root) = project();
    let (mut app, lead, _) = with_lead(dir.path(), &root);
    let row = team_row(&mut app, "Reviewer");
    assert!(!row.contains("Link an agent"), "the lead alone: {row}");

    let (helper, _) = started(&mut app, &lead, None);
    let row = team_row(&mut app, "Reviewer");
    assert!(
        row.contains("Link an agent…") && row.contains("[Open in"),
        "{row}"
    );
    let tester = team_row(&mut app, "Tester");
    assert!(
        !tester.contains("Link an agent"),
        "no harness role: {tester}"
    );
    let offered: Vec<String> = (app.role_link_items("reviewer").into_iter())
        .filter(|item| !item.heading)
        .map(|item| item.label.to_string())
        .collect();
    // Each by its tab's name, as the person knows it.
    let tab = |app: &App, name: &str| app.dock.session_label(app.member_index(name).unwrap());
    let helper_tab = tab(&app, &helper);
    assert_eq!(offered, std::slice::from_ref(&helper_tab), "not the lead");

    let (x, y) = on_row(&screen(&app), "Reviewer", "Link an agent");
    click(&mut app, (x + 1, y));
    let by = tab(&app, lead.name.as_deref().unwrap());
    let (x, y) = menu_row(&app, &format!("started by {by}"), &helper_tab);
    click(&mut app, (x + 1, y));
    let said = team_said(&app);
    assert!(
        said.starts_with(&format!("{helper_tab} is the Reviewer now."))
            && said.contains("only a label"),
        "{said}"
    );
    let index = app.member_index(&helper).unwrap();
    let member = app.dock.sessions[index].member.clone().unwrap();
    assert_eq!(member.role.as_deref(), Some("reviewer"));
    let row = team_row(&mut app, "Reviewer");
    assert!(
        row.contains(&format!("{helper_tab} ")) && row.contains("[Unlink]"),
        "{row}"
    );
    assert_eq!(give_note(&app, "Reviewer"), "free");

    let (x, y) = on_row(&screen(&app), "Reviewer", "[Unlink]");
    click(&mut app, (x + 1, y));
    assert_eq!(
        team_said(&app),
        format!("{helper_tab} isn't the Reviewer now.")
    );
    let member = app.dock.sessions[index].member.clone().unwrap();
    assert_eq!(member.role, None);
    assert!(!app.dock.sessions[index].exited, "it runs on");
    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains("Link an agent…"), "{row}");

    // One that's another role moves, no unlinking first.
    let before = app.dock.sessions.len();
    let (x, y) = on_row(&screen(&app), "Tester", "[Open in");
    click(&mut app, (x + 1, y));
    app.poll();
    assert_eq!(
        app.dock.sessions.len(),
        before + 1,
        "Team opened the Tester"
    );
    let tester = app
        .dock
        .sessions
        .last()
        .unwrap()
        .called()
        .unwrap()
        .to_string();
    shows_in(&mut app, &tester, "fake agent up");
    let tester = tab(&app, &tester);
    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains("Link an agent…"), "{row}");
    let (x, y) = on_row(&screen(&app), "Reviewer", "Link an agent");
    click(&mut app, (x + 1, y));
    let (x, y) = menu_row(&app, "now the Tester", &tester);
    click(&mut app, (x + 1, y));
    let said = team_said(&app);
    assert!(
        said.starts_with(&format!("{tester} is the Reviewer now, not the Tester.")),
        "{said}"
    );
    let row = team_row(&mut app, "Tester");
    assert!(row.contains("[Open in"), "the Tester is nobody now: {row}");
    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains(&format!("{tester} ")), "{row}");
}

/// Before the harness is approved there are no roles to link (#198): `cellix agent role`
/// refuses, saying that it can link once the harness is approved and how, and `--role` says the
/// same. Once the harness is approved, the same call links the agent that was started before.
/// A lead asked to start the whole harness may do it before the person approves.
#[test]
fn a_role_named_before_approval_says_to_link_it_once_approved_and_then_links() {
    use std::os::unix::fs::PermissionsExt;
    let _home = Home::new();
    let (dir, root) = project();
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    let typed = dir.path().join("typed");
    std::fs::create_dir_all(&typed).unwrap();
    let program = dir.path().join("fake-agent");
    std::fs::write(&program, fake(&typed)).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.agent_program = Some(program.display().to_string());
    let person = Caller {
        name: None,
        held: None,
        agent: false,
    };

    let named = run(&app, Some("reviewer"));
    let asked = call(&mut app, &person, named);
    let said = answered(&mut app, &asked);
    assert_eq!(said.code, code::USAGE, "{said:?}");
    assert!(
        said.error.contains("once it's approved") && said.error.contains("cellix agent role"),
        "--role says how to link it after: {said:?}"
    );

    let (helper, _) = started(&mut app, &person, None);
    let said = say_role(&mut app, &person, helper.clone(), Some("reviewer".into()));
    assert_eq!(said.code, code::USAGE, "{said:?}");
    assert!(
        said.error.contains("no harness approved yet")
            && said.error.contains("once it's approved")
            && said
                .error
                .contains(&format!("cellix agent role {helper} reviewer"))
            && said.error.contains("Link an agent…")
            && !said.error.contains("--role"),
        "agent role names no --role it hasn't: {said:?}"
    );

    approved_with_roles(&root);
    let said = say_role(&mut app, &person, helper.clone(), Some("reviewer".into()));
    assert_eq!(said.code, code::OK, "{said:?}");
    let row = team_row(&mut app, "Reviewer");
    assert!(row.contains("[Open]") && row.contains("free"), "{row}");
}

/// The card asking whether an agent may start another shows over Manage harness (#198): the
/// page took the whole of drawing and returned before the card, so a lead asked from the page to
/// start the harness waited on a card the person couldn't see, with only "An agent needs you"
/// in the bar. Asked here as the folder's broker asks a window.
#[test]
fn the_card_asking_to_start_an_agent_shows_over_manage_harness() {
    let _home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    let mut app = App::new(root.clone(), (150, 50));
    app.agents.pretend_installed(&["claude", "codex"]);
    app.team.remote = true;
    app.run(Command::ManageProjectHarness);
    app.poll();
    let grid = screen(&app);
    assert!(grid.text().contains("TEAM"), "{}", grid.text());
    let start = crate::team_core::Start {
        name: "codex-1".into(),
        kind: "codex".into(),
        program: vec!["codex".into()],
        folder: root.clone(),
        task: None,
        task_arg: false,
        parent: None,
        outlive: false,
        by: "Claude Code".into(),
        tab: None,
        place: None,
        env: Vec::new(),
        role: Some("reviewer".into()),
        note: None,
    };
    app.broker_note(cellix_agent::route::Note::Consent {
        key: "start:codex-1#1".into(),
        title: "wants to start codex-1".into(),
        detail: String::new(),
        session: "harness-lead-1".into(),
        caller: None,
        start: serde_json::to_value(&start).unwrap(),
    });
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        text.contains("TEAM") && text.contains("Always Allow Here") && text.contains("Allow"),
        "the card over the page:\n{text}"
    );
}
