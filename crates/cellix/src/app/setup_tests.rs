//! The Project setup page, driven as a person would: a new project answered and its harness
//! changed, saved and approved; a saved draft reopened; an agent's proposal with its reasons;
//! an existing project's two ways in; Cancel; a narrow pane; and the page on pixels. Each on a
//! folder the test makes, read off the drawn grid, with a home folder of the test's own.

use std::fs;
use std::path::{Path, PathBuf};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint};
use tempfile::TempDir;

use super::App;
use crate::harness::{self, FILE_NAME};
use crate::setup_page::Hit;

#[test]
fn setup_describes_only_available_role_choices_and_distinguishes_plan_steps_from_todos() {
    use crate::setup_page::{Manage, Origin, Page, PlanShown};
    let _home = Home::new();
    let (_dir, root) = project();
    let mut app = App::new(root.clone(), (150, 60));
    let mut proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        None,
    )
    .unwrap();
    harness::workflow::select(&mut proposal, "single-lead").unwrap();
    app.setup_page = Some(Page::reviewing(&root, proposal, Origin::New));
    let text = screen(&app).text();
    assert!(text.contains("ROLES IT ADDS"));
    assert!(!text.contains("Same as lead"));

    let mut managed = Page::managing(
        &root,
        Manage {
            pinned: 1,
            ..Default::default()
        },
    );
    managed.plan = Some(PlanShown {
        lines: vec!["Step 1 · Tester tab".into()],
        out: vec![1],
        caption: String::new(),
    });
    app.setup_page = Some(managed);
    let text = screen(&app).text();
    assert!(text.contains("Tester tab"));
    assert!(text.contains("no to-dos assigned yet"));
    assert!(!text.contains("nothing given out yet"));
}

/// A home folder of the test's own for what this thread approves and tracks, given back as
/// it was when the test ends.
pub(crate) struct Home(#[allow(dead_code)] TempDir);

impl Home {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dunce::canonicalize(dir.path()).unwrap();
        crate::settings::TEST_HOME.with(|home| *home.borrow_mut() = Some(path));
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        dunce::canonicalize(self.0.path()).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        crate::settings::TEST_HOME.with(|home| *home.borrow_mut() = None);
    }
}

/// A project folder, by its real path, as Cellix opens one.
pub(crate) fn project() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path())
        .unwrap()
        .join("invoice-import");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("README.md"), "# Invoice import\n").unwrap();
    (dir, root)
}

pub(super) fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// Where `words` start on screen, on the first row with them.
pub(super) fn place(grid: &Grid, words: &str) -> (u16, u16) {
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains(words))
        .unwrap_or_else(|| panic!("{words:?} isn't drawn:\n{}", grid.text()));
    let text = grid.row_text(y);
    let at = text.find(words).unwrap();
    (text[..at].chars().count() as u16, y)
}

/// Where `words` are on the row that also has `row`.
pub(super) fn on_row(grid: &Grid, row: &str, words: &str) -> (u16, u16) {
    let (_, y) = place(grid, row);
    let text = grid.row_text(y);
    let at = text
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} isn't on the row of {row:?}: {text}"));
    (text[..at].chars().count() as u16, y)
}

pub(super) fn click(app: &mut App, (x, y): (u16, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// Presses what shows `words`, a column into them.
pub(super) fn press(app: &mut App, words: &str) {
    let (x, y) = place(&screen(app), words);
    click(app, (x + 1, y));
}

/// Unfolds Manage harness's settings: Pause, who leads, what roles open in, the agents it
/// can use, replace or remove.
pub(super) fn unfold(app: &mut App) {
    if !app.setup_page.as_ref().unwrap().settings_open {
        press(app, "HARNESS SETTINGS");
    }
}

/// Where `words` start on the first row after `heading` with them.
fn place_after(grid: &Grid, heading: &str, words: &str) -> (u16, u16) {
    on_row_after(grid, heading, words, words)
}

/// Where `words` are on the first row after `heading` that also has `row`.
fn on_row_after(grid: &Grid, heading: &str, row: &str, words: &str) -> (u16, u16) {
    let (_, top) = place(grid, heading);
    let y = (top + 1..grid.height())
        .find(|y| grid.row_text(*y).contains(row))
        .unwrap_or_else(|| panic!("no {row:?} after {heading:?}:\n{}", grid.text()));
    let text = grid.row_text(y);
    let at = text
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} isn't on the row of {row:?}: {text}"));
    (text[..at].chars().count() as u16, y)
}

fn key(app: &mut App, key: Key) {
    app.handle(Event::Key(KeyEvent::plain(key)));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, Key::Char(c));
    }
}

/// A new project answered through its two steps and changed on its Review: the workflow and
/// a role's agent change in place, Save draft writes those choices to the workspace's file,
/// and Approve records the revision and tracks the project in Compass.
#[cfg(unix)]
#[test]
fn a_new_project_is_set_up_on_the_page_saved_and_approved() {
    let home = Home::new();
    let (_dir, root) = project();
    let mut app = App::new(root.clone(), (150, 60));
    assert!(
        app.view.measure.in_cells(),
        "the cell tier, where every row is text"
    );
    app.run(Command::SetupProjectHarness);
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Project setup",
        "Set up invoice-import",
        "1 Outcome",
        "What should this project deliver?",
        "What kind of work is it?",
        "How will you know it's done?",
        "[Cancel]",
        "[Next]",
    ] {
        assert!(text.contains(words), "{words:?} isn't on the page:\n{text}");
    }
    assert!(app.dock.sessions.is_empty(), "no terminal runs the setup");
    // The objective's box has the keyboard as the page opens.
    typed(&mut app, "Import supplier invoices and reconcile them");
    press(&mut app, "[UI]");
    press(&mut app, "+ Add a criterion");
    typed(&mut app, "Every sample invoice reconciles");
    key(&mut app, Key::Enter);
    typed(&mut app, "Mismatches show their line");
    key(&mut app, Key::Enter);
    let grid = screen(&app);
    assert!(grid.text().contains("[✓ UI]"), "{}", grid.text());
    assert!(grid.text().contains("2 Mismatches show their line"));
    press(&mut app, "[Next]");
    let grid = screen(&app);
    assert!(
        grid.text().contains("Who leads the work?"),
        "{}",
        grid.text()
    );
    // Each choice says what picking it does, in a line under the choices.
    let text = grid.text();
    for words in [
        "Recommended: starts whichever agent is signed in.",
        "Claude Code: starts Claude Code as the lead.",
        "Codex: starts Codex as the lead.",
        "Single lead: one agent, checking its own work.",
        "Lead + reviewer: starts a second agent to check the lead.",
        "Lead + designer: starts a designer for the journey.",
    ] {
        assert!(
            text.contains(words),
            "{words:?} isn't on the Team step:\n{text}"
        );
    }
    press(&mut app, "Codex");
    press(&mut app, "Single lead");
    press(&mut app, "[Next]");
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "The harness for invoice-import",
        "Draft, not saved",
        "WHAT COUNTS AS DONE",
        "Import supplier invoices and reconcile them",
        "Every sample invoice reconciles",
        "HOW THE AGENTS WORK",
        "ROLES IT ADDS TO THIS PROJECT",
        "Project lead",
        "CHECKS BEFORE ACCEPTANCE",
        "Each journey rendered and looked at",
        "Start the lead",
        "[Save draft]",
        "[Approve]",
    ] {
        assert!(
            text.contains(words),
            "{words:?} isn't on the Review:\n{text}"
        );
    }
    assert!(!text.contains("Reviewer"), "a single lead adds no reviewer");
    // The Review explains the choices available in this workflow.
    assert!(text.contains("Codex: starts Codex as the lead."), "{text}");
    assert!(
        text.contains("Lead + reviewer: starts a second agent"),
        "{text}"
    );
    assert!(
        !text.contains("Same as lead uses the lead's agent"),
        "{text}"
    );
    // The workflow changes in place, and adds its reviewer, whose agent changes too.
    press(&mut app, "Lead + reviewer");
    let grid = screen(&app);
    assert!(grid.text().contains("Workflow changed."), "{}", grid.text());
    assert!(
        grid.text().contains("Same as lead uses the lead's agent"),
        "{}",
        grid.text()
    );
    // A reviewer that names no agent runs on the lead's, and says so.
    // Which agent that is, by name (to-do #71), on a row under its work where both don't
    // fit on one.
    place(&grid, "checks reported work");
    let (_, y) = place(&grid, "Same as lead (Codex)");
    // Claude Code on its own, after the lead's.
    let row = grid.row_text(y);
    let at = row.rfind("Claude Code").unwrap();
    click(&mut app, (row[..at].chars().count() as u16 + 1, y));
    assert!(screen(&app).text().contains("Reviewer changed."));
    assert!(
        !root.join(FILE_NAME).exists(),
        "nothing's written before Save"
    );
    press(&mut app, "[Save draft]");
    let saved = harness::read_file(&root.join(FILE_NAME)).unwrap();
    assert_eq!(
        saved.contract.objective,
        "Import supplier invoices and reconcile them"
    );
    assert_eq!(
        saved.contract.acceptance_criteria,
        [
            "Every sample invoice reconciles",
            "Mismatches show their line"
        ]
    );
    assert!(saved.contract.modules.iter().any(|m| m.id == "ui"));
    assert_eq!(saved.strategy.preferred_lead.as_deref(), Some("codex"));
    let flow = saved.strategy.workflow.as_ref().unwrap();
    assert_eq!(flow.id, "independent-review");
    let reviewer = flow.roles.iter().find(|r| r.id == "reviewer").unwrap();
    assert_eq!(reviewer.preferred_providers, ["claude"]);
    assert!(screen(&app).text().contains("Draft saved, not approved"));
    // Approved with the lead left for later: the revision is recorded, and Compass tracks it.
    press(&mut app, "Start the lead");
    press(&mut app, "[Approve]");
    let history = crate::harness_revisions::History::read(&root).unwrap();
    assert_eq!(history.revisions.len(), 1);
    assert_eq!(history.revisions[0].proposal, saved);
    let tracked = fs::read_to_string(home.path().join(".config/cellix/settings.json")).unwrap();
    assert!(tracked.contains("invoice-import"), "{tracked}");
    let text = screen(&app).text();
    assert!(
        text.contains("Approved. Compass tracks invoice-import."),
        "{text}"
    );
    assert!(text.contains("[Manage harness]"), "{text}");
    assert!(
        !text.contains("[Approve]"),
        "an approved harness only shows"
    );
    // Its roles are written for the project, as every approval writes them.
    let roles = root.join(".cellix/roles");
    let lead = fs::read_to_string(roles.join("lead.md")).unwrap();
    assert!(lead.contains("agent: codex"), "{lead}");
    let reviewer = fs::read_to_string(roles.join("reviewer.md")).unwrap();
    assert!(reviewer.contains("agent: claude"), "{reviewer}");
}

/// A saved draft opens on its Review, a change to it says it isn't saved, and Escape leaves the
/// file as it was. A harness approved as it's saved opens to be read, with Manage harness.
#[cfg(unix)]
#[test]
fn a_saved_draft_reopens_on_the_review_and_an_approved_one_only_shows() {
    let _home = Home::new();
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        None,
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let before = fs::read(root.join(FILE_NAME)).unwrap();
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::AdoptProjectHarness);
    let text = screen(&app).text();
    assert!(text.contains("Draft saved, not approved"), "{text}");
    assert!(text.contains("Check the calibration"), "{text}");
    assert!(
        text.contains("[Cancel]"),
        "a draft's Review is left by Cancel"
    );
    press(&mut app, "[Edit]");
    for _ in 0.."calibration".len() {
        key(&mut app, Key::Backspace);
    }
    typed(&mut app, "pressure readings");
    key(&mut app, Key::Enter);
    let text = screen(&app).text();
    assert!(text.contains("Check the pressure readings"), "{text}");
    assert!(text.contains("Changes not saved"), "{text}");
    key(&mut app, Key::Esc);
    assert!(app.setup_page.is_none(), "Escape closes the page");
    assert_eq!(fs::read(root.join(FILE_NAME)).unwrap(), before);
    // Approved as saved: read only, Manage harness in place of Approve.
    let history = crate::harness_revisions::History::read(&root).unwrap();
    crate::harness_setup::activate(&root, &history, proposal).unwrap();
    app.run(Command::SetupProjectHarness);
    let text = screen(&app).text();
    assert!(
        text.contains("Approved. Change it in Manage harness."),
        "{text}"
    );
    assert!(text.contains("[Manage harness]"), "{text}");
    for gone in ["[Approve]", "[Save draft]", "[Edit]", "Start the lead"] {
        assert!(
            !text.contains(gone),
            "{gone:?} on an approved harness:\n{text}"
        );
    }
}

/// An agent's proposal opens on the Review with the reasons it gave under each choice, a
/// guess in the colour of what needs a look. One outside the workspace is refused.
#[test]
fn an_offered_proposal_opens_on_the_review_with_its_reasons() {
    let (_dir, root) = project();
    let drafts = root.join(".cellix");
    fs::create_dir_all(&drafts).unwrap();
    let mut proposal = harness::preview(
        "Beat the reproduced baseline",
        &["science", "publication"],
        &[],
        None,
    )
    .unwrap();
    harness::workflow::select(&mut proposal, "independent-review").unwrap();
    fs::write(
        drafts.join("harness-draft.json"),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    let reasons = serde_json::json!({
        "objective": "From PLAN.md and the paper's abstract.",
        "workflow": "Science needs a reviewer who didn't run the experiment.",
        "lead": "A guess: most recent commits came from Codex sessions.",
    });
    fs::write(
        drafts.join("harness-draft.reasons.json"),
        serde_json::to_vec(&reasons).unwrap(),
    )
    .unwrap();
    let mut app = App::new(root.clone(), (150, 70));
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().join("draft.json");
    fs::write(&outside, serde_json::to_vec(&proposal).unwrap()).unwrap();
    let refused = app.offer_harness(&outside);
    assert!(refused.contains("in this workspace"), "{refused}");
    assert!(app.setup_page.is_none());
    let said = app.offer_harness(&drafts.join("harness-draft.json"));
    assert!(said.contains("Opened the proposal"), "{said}");
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Proposed by Harness Architect",
        "Each choice says why",
        "From PLAN.md and the paper's abstract.",
        "Science needs a reviewer who didn't run the experiment.",
        "A guess: most recent commits came from Codex sessions.",
        "[Scan again]",
    ] {
        assert!(
            text.contains(words),
            "{words:?} isn't on the Review:\n{text}"
        );
    }
    let colour_of = |words: &str| {
        grid.paint.iter().find_map(|p| match p {
            Paint::Text { text, color, .. } if text.contains(words) => Some(*color),
            _ => None,
        })
    };
    let guess = crate::setup_page::guess_colour(&app.view.theme);
    assert_eq!(
        colour_of("A guess: most recent"),
        Some(guess),
        "a guess is marked"
    );
    assert_ne!(colour_of("From PLAN.md"), Some(guess));
    // Saved, it's the workspace's draft, and nothing else in the project changed.
    press(&mut app, "[Save draft]");
    assert_eq!(harness::read_file(&root.join(FILE_NAME)).unwrap(), proposal);
}

/// A stand-in for an agent's program, which writes the arguments it was started with, one a
/// line, to the file this returns.
#[cfg(unix)]
fn stand_in(app: &mut App, dir: &Path) -> PathBuf {
    let heard = dir.join("heard.txt");
    let fake = dir.join("agent");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' started \"$@\" > '{0}.part'\nmv '{0}.part' '{0}'\nsleep 9\n",
        heard.display()
    );
    crate::test_program::write_program(&fake, script).unwrap();
    app.agent_program = Some(fake.display().to_string());
    heard
}

/// An existing project offers both ways in. Scan with an agent starts the Harness Architect
/// role in the side pane, given its prompt, and says it's reading; Answer the questions goes
/// to the new-project steps, filled from what Cellix saw.
#[cfg(unix)]
#[test]
fn adopting_offers_both_ways_and_a_scan_starts_the_harness_architect() {
    let (dir, root) = project();
    fs::create_dir(root.join(".storybook")).unwrap();
    let mut app = App::new(root.clone(), (150, 50));
    app.agents.pretend_installed(&["claude"]);
    let heard = stand_in(&mut app, dir.path());
    app.run(Command::AdoptProjectHarness);
    let text = screen(&app).text();
    for words in [
        "Adopt a harness for invoice-import",
        "Scan with an agent",
        "recommended",
        "Answer the questions",
        "WHAT IT READS",
        "README, AGENTS.md and CLAUDE.md",
    ] {
        assert!(text.contains(words), "{words:?} isn't on the page:\n{text}");
    }
    press(&mut app, "Scan with an agent");
    assert_eq!(app.dock.sessions.len(), 1, "the Harness Architect starts");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let said = loop {
        app.poll();
        if let Ok(said) = fs::read_to_string(&heard)
            && said.ends_with('\n')
        {
            break said;
        }
        assert!(std::time::Instant::now() < deadline, "the agent never ran");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let role = crate::roles::find(&root, None)
        .into_iter()
        .find(|r| r.name == "Harness Architect")
        .unwrap();
    assert!(said.contains(&role.prompt), "{said}");
    assert!(screen(&app).text().contains("reading…"));
    // The page stays while the agent reads, and the questions are a press away.
    press(&mut app, "Answer the questions");
    let text = screen(&app).text();
    assert!(text.contains("What should this project deliver?"), "{text}");
    assert!(
        text.contains("[✓ UI]"),
        "filled from the .storybook it saw:\n{text}"
    );
    assert!(text.contains("Cellix saw:"), "{text}");
}

/// Cancel on the questions and Escape on the Review close the page, and nothing is written.
#[test]
fn cancel_writes_nothing() {
    let (_dir, root) = project();
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::SetupProjectHarness);
    typed(&mut app, "Ship the importer");
    press(&mut app, "[Cancel]");
    assert!(app.setup_page.is_none());
    app.run(Command::SetupProjectHarness);
    typed(&mut app, "Ship the importer");
    key(&mut app, Key::Enter);
    key(&mut app, Key::Enter);
    assert!(screen(&app).text().contains("Draft, not saved"));
    key(&mut app, Key::Esc);
    assert!(app.setup_page.is_none());
    let left: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, [std::ffi::OsString::from("README.md")]);
}

/// In a narrow pane the Review stacks its labels over what they label and puts a row of
/// choices too long for its row one under another; every control is still reached by Tab,
/// in view when it has the keyboard, and none stands on another.
#[test]
fn a_narrow_page_keeps_every_control_reachable() {
    let (_dir, root) = project();
    let mut proposal =
        harness::preview("Reconcile the ledgers", &["ui"], &["Totals match"], None).unwrap();
    harness::workflow::select(&mut proposal, "independent-review").unwrap();
    harness::save(&root, &proposal).unwrap();
    let mut app = App::new(root, (56, 30));
    app.run(Command::SetupProjectHarness);
    let laid = app.setup_laid().unwrap();
    let stops = laid.stops();
    for wanted in [
        Hit::EditObjective,
        Hit::AddCriterion,
        Hit::Workflow("native-design".into()),
        Hit::Lead(Some("codex".into())),
        Hit::RoleAgent("reviewer".into(), "codex".into()),
        Hit::StartLead,
        Hit::SaveDraft,
        Hit::Approve,
        Hit::Cancel,
    ] {
        let mut seen = false;
        for _ in 0..stops.len() + 2 {
            key(&mut app, Key::Tab);
            if app.setup_page.as_ref().unwrap().focus.as_ref() == Some(&wanted) {
                seen = true;
                break;
            }
        }
        assert!(seen, "Tab never reached {wanted:?}");
        let laid = app.setup_laid().unwrap();
        let rect = laid
            .rect(&wanted)
            .unwrap_or_else(|| panic!("{wanted:?} isn't in view with the keyboard on it"));
        let sheet = app.sheet_area();
        assert!(
            rect.x >= sheet.x && rect.right() <= sheet.right(),
            "{wanted:?} at {rect:?} runs off the sheet {sheet:?}"
        );
        for (other, hit) in &laid.spots {
            if hit != &wanted {
                let apart = other.right() <= rect.x || rect.right() <= other.x || other.y != rect.y;
                assert!(
                    apart,
                    "{wanted:?} at {rect:?} stands on {hit:?} at {other:?}"
                );
            }
        }
    }
    let text = screen(&app).text();
    assert!(text.contains("Lead + designer"), "{text}");
}

/// Where there are pixels the page draws as it does on cells: the tab's mark, the words of
/// the Review, and the switch.
#[test]
fn the_page_draws_on_pixels() {
    let (_dir, root) = project();
    let proposal = harness::preview("Reconcile the ledgers", &["ui"], &[], None).unwrap();
    harness::save(&root, &proposal).unwrap();
    let mut app = App::new(root, (150, 50));
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 50)));
    app.run(Command::SetupProjectHarness);
    let grid = screen(&app);
    let icons: Vec<_> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Icon { icon, .. } => Some(*icon),
            _ => None,
        })
        .collect();
    assert!(
        icons.contains(&cellix_render::Icon::Layers),
        "the tab's mark"
    );
    let words: String = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("|");
    for said in [
        "Project setup",
        "The harness for invoice-import",
        "Reconcile the ledgers",
        "Start the lead",
        "Approve",
    ] {
        assert!(words.contains(said), "{said:?} isn't painted: {words}");
    }
}

/// Manage harness is a page, as the setup page's Review is, not a terminal: from the approved
/// Review or its command it says the work runs, who leads, the agents it can use and how the
/// revision goes. Each change is asked about in the foot first and wants a reason: Pause, then
/// Resume, moving the lead and marking an agent unavailable, each read back from the harness's
/// own records. Escape lets a question go; Open its review goes back to the Review.
#[cfg(unix)]
#[test]
fn manage_harness_is_a_page_whose_changes_are_asked_in_its_foot() {
    use crate::harness_revisions::{History, leadership};
    let _home = Home::new();
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = History::read(&root).unwrap();
    crate::harness_setup::activate(&root, &history, proposal).unwrap();
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::SetupProjectHarness);
    press(&mut app, "[Manage harness]");
    let text = screen(&app).text();
    for words in [
        "Manage harness",
        "Manage invoice-import",
        // From the sessions: no lead is open, so nothing runs yet.
        "Not started",
        "NOW",
        "HOW IT'S GOING",
        "Done 0 of 0",
        "nothing given out yet",
        "HARNESS SETTINGS",
        "Pause, pace, who leads, agents it can use, replace or remove",
        "[Close]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // The settings are folded until pressed.
    assert!(!text.contains("[Pause…]"), "{text}");
    unfold(&mut app);
    let text = screen(&app).text();
    for words in [
        "Not started: start the lead",
        "[Pause…]",
        "WHO LEADS",
        "Claude Code",
        "[Move to Codex…]",
        "AGENTS IT CAN USE",
        "REPLACE OR REMOVE",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(app.dock.sessions.is_empty(), "no terminal was started");

    // Pause: asked in the foot, and not without a reason.
    press(&mut app, "[Pause…]");
    let text = screen(&app).text();
    assert!(text.contains("Pause invoice-import?"), "{text}");
    assert!(History::read(&root).unwrap().pause_record().is_none());
    press(&mut app, "[Pause]");
    assert!(screen(&app).text().contains("Say why first"));
    assert!(History::read(&root).unwrap().pause_record().is_none());
    typed(&mut app, "Waiting on the ledger export");
    // The descender of the g needs the same space here as in Objective.
    {
        use cellix_render::{FontMeasure, RegionKind, UNIT};
        let cells = app.view.measure.clone();
        app.set_measure(std::rc::Rc::new(FontMeasure::new(19, 56).with_type_row(40)));
        let grid = screen(&app);
        let (_, row) = place(&grid, "Waiting on the ledger export");
        let reason = grid
            .regions()
            .iter()
            .find(|r| r.kind == RegionKind::Field && r.bounds.y / UNIT == i32::from(row))
            .expect("Why field");
        assert_eq!(reason.bounds.h, UNIT);
        app.set_measure(cells);
    }
    key(&mut app, Key::Enter);
    let paused = History::read(&root).unwrap();
    let record = paused.pause_record().expect("paused");
    assert_eq!(record.reason, "Waiting on the ledger export");
    let text = screen(&app).text();
    for words in [
        "Paused by you",
        "[Resume…]",
        "Paused: Waiting on the ledger export",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }

    // Resume, the same way, by its button.
    press(&mut app, "[Resume…]");
    assert!(screen(&app).text().contains("Resume invoice-import?"));
    typed(&mut app, "The export is back");
    press(&mut app, "[Resume]");
    assert!(History::read(&root).unwrap().pause_record().is_none());
    assert!(screen(&app).text().contains("Resumed"));

    // The lead moves to Codex.
    press(&mut app, "[Move to Codex…]");
    let text = screen(&app).text();
    assert!(
        text.contains("Move the lead from Claude Code to Codex?"),
        "{text}"
    );
    typed(&mut app, "Claude Code is over its limit");
    key(&mut app, Key::Enter);
    let status = leadership::inspect(&root, None).unwrap();
    assert_eq!(status["coordination"]["lead"], "codex", "{status}");
    assert!(screen(&app).text().contains("Codex leads now."));

    // Claude Code marked unavailable by its switch.
    let laid = app.setup_laid().unwrap();
    let switch = laid
        .rect(&Hit::Available("claude".into(), false))
        .expect("Claude Code's switch");
    click(&mut app, (switch.x + 1, switch.y));
    assert!(
        screen(&app)
            .text()
            .contains("Mark Claude Code unavailable?")
    );
    typed(&mut app, "Out of quota until Monday");
    key(&mut app, Key::Enter);
    let status = leadership::inspect(&root, None).unwrap();
    assert_eq!(
        status["coordination"]["availability"]["claude"], "unavailable",
        "{status}"
    );
    let text = screen(&app).text();
    assert!(text.contains("Out of quota until Monday"), "{text}");

    // Escape lets a question go, writing nothing.
    press(&mut app, "[Pause…]");
    key(&mut app, Key::Esc);
    assert!(app.setup_page.as_ref().unwrap().ask.is_none());
    assert!(History::read(&root).unwrap().pause_record().is_none());

    // Open its review: the approved harness, to read.
    press(&mut app, "Open its review");
    assert!(
        screen(&app)
            .text()
            .contains("Approved. Change it in Manage harness.")
    );
    // And the palette's command opens Manage harness here too.
    app.run(Command::ManageProjectHarness);
    assert!(screen(&app).text().contains("Manage invoice-import"));
}

/// An approved harness, its roles written as approval writes them, the Harness Architect's
/// draft beside it, and the record's file in the test's home: what Manage harness's Start
/// over and Remove harness take away.
#[cfg(unix)]
pub(crate) fn approved_with_roles(root: &Path) {
    use crate::harness_revisions::History;
    let mut proposal = harness::preview(
        "Check the calibration",
        &["engineering", "ui"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    // A lead and a reviewer, so there are roles of more than one.
    crate::harness_setup::apply(
        &mut proposal,
        crate::harness_setup::Change::Workflow("independent-review".into()),
    )
    .unwrap();
    harness::save(root, &proposal).unwrap();
    let history = History::read(root).unwrap();
    let revision = crate::harness_setup::activate(root, &history, proposal).unwrap();
    let written = crate::harness_revisions::roles::write(root, &revision).unwrap();
    assert!(!written.is_empty(), "approval wrote its roles");
    for draft in [
        ".cellix/harness-draft.json",
        ".cellix/harness-draft.reasons.json",
    ] {
        fs::write(root.join(draft), "{}").unwrap();
    }
}

/// Manage harness starts the harness over: asked in the foot with a reason, it takes the
/// approved harness off (its record kept aside with the reason), with its file, the agent's
/// draft and the roles nobody changed, and opens setup's first screen, from which the
/// questions start a new one. A role the person changed stays.
#[cfg(unix)]
#[test]
fn manage_harness_starts_the_harness_over_from_the_first_screen() {
    use crate::harness_revisions::History;
    let home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    let roles = root.join(".cellix/roles");
    assert!(
        roles.join("reviewer.md").is_file(),
        "approval wrote a reviewer"
    );
    let mut kept = fs::read_to_string(roles.join("lead.md")).unwrap();
    kept.push_str("\nAlso check the dashboards.\n");
    fs::write(roles.join("lead.md"), &kept).unwrap();
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::ManageProjectHarness);
    unfold(&mut app);
    let text = screen(&app).text();
    for words in ["REPLACE OR REMOVE", "[Replace…]", "[Remove…]"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }

    // Asked first, and not without a reason; Escape lets it go with nothing taken away.
    press(&mut app, "[Replace…]");
    let text = screen(&app).text();
    assert!(text.contains("Replace invoice-import's harness?"), "{text}");
    key(&mut app, Key::Esc);
    assert!(History::read(&root).unwrap().head().is_some());
    press(&mut app, "[Replace…]");
    press(&mut app, "[Start over]");
    assert!(screen(&app).text().contains("Say why first"));
    assert!(History::read(&root).unwrap().head().is_some());
    assert!(root.join(FILE_NAME).is_file());

    typed(&mut app, "The project changed course");
    key(&mut app, Key::Enter);
    assert!(
        History::read(&root).unwrap().head().is_none(),
        "no approved harness"
    );
    for gone in [
        FILE_NAME,
        ".cellix/harness-draft.json",
        ".cellix/harness-draft.reasons.json",
        ".cellix/roles/reviewer.md",
    ] {
        assert!(!root.join(gone).exists(), "{gone} is still there");
    }
    assert_eq!(
        fs::read_to_string(roles.join("lead.md")).unwrap(),
        kept,
        "the role the person changed stays"
    );
    // The record is kept aside, with its reason.
    let removed = home.path().join(".config/cellix/harness-revisions/removed");
    let archived: Vec<_> = fs::read_dir(&removed).unwrap().flatten().collect();
    assert_eq!(archived.len(), 1);
    let record = fs::read_to_string(archived[0].path()).unwrap();
    assert!(record.contains("The project changed course"), "{record}");
    assert!(record.contains("Check the calibration"), "{record}");

    // Setup's first screen, saying what was taken away; the questions start a new one.
    let text = screen(&app).text();
    for words in [
        "Project setup",
        "Adopt a harness for invoice-import",
        "Took the harness off",
        "Scan with an agent",
        "Answer the questions",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    press(&mut app, "Answer the questions");
    let text = screen(&app).text();
    assert!(text.contains("What should this project deliver?"), "{text}");
}

/// Manage harness removes the harness: asked in the foot with a reason, it's taken off with
/// its file, the agent's draft and its roles, the page closes, and there's nothing left to
/// manage.
#[cfg(unix)]
#[test]
fn manage_harness_removes_the_harness() {
    use crate::harness_revisions::History;
    let _home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::ManageProjectHarness);
    unfold(&mut app);
    press(&mut app, "[Remove…]");
    let text = screen(&app).text();
    assert!(text.contains("Remove invoice-import's harness?"), "{text}");
    typed(&mut app, "We don't need one here");
    press(&mut app, "[Remove harness]");
    assert!(app.setup_page.is_none(), "the page closes");
    assert!(History::read(&root).unwrap().head().is_none());
    for gone in [
        FILE_NAME,
        ".cellix/harness-draft.json",
        ".cellix/harness-draft.reasons.json",
        ".cellix/roles",
    ] {
        assert!(!root.join(gone).exists(), "{gone} is still there");
    }
    assert!(
        root.join("README.md").is_file(),
        "the project's own files stay"
    );
    // Nothing to manage now; setting up starts from the first screen.
    app.run(Command::ManageProjectHarness);
    assert!(app.setup_page.is_none());
    app.run(Command::AdoptProjectHarness);
    let text = screen(&app).text();
    assert!(
        text.contains("Adopt a harness for invoice-import"),
        "{text}"
    );
}

/// Manage harness's Team lists the harness's roles and the person's own, one row a role with
/// its agent: a role of the harness's own opens once the lead starts, and one of the person's
/// has its own Open in, in the agent picked for it under Harness settings, which is kept. The
/// press opens it told its role, and its row then says what its tab is doing; it isn't opened
/// twice. Now's Start the lead starts the lead as the approved harness's lead, through the
/// broker, not as a tab of its own.
#[cfg(unix)]
#[test]
fn manage_harness_opens_the_ticked_roles_with_one_press() {
    use super::start::tests::{heard, stand_in};
    let _home = Home::new();
    let (dir, root) = project();
    approved_with_roles(&root);
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    let file = stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let text = screen(&app).text();
    for words in [
        "TEAM",
        "Project lead",
        "Reviewer",
        "opens once the lead starts",
        "Tester",
        "[Open in Claude Code]",
        "[Start the lead]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("Harness Architect"), "{text}");
    // The lead's row says its agent, and that it isn't started.
    let grid = screen(&app);
    let (_, team) = place(&grid, "TEAM");
    let lead_row = (team..grid.height())
        .map(|y| grid.row_text(y))
        .find(|row| row.contains("Project lead"))
        .unwrap();
    assert!(lead_row.contains("Claude Code"), "{lead_row}");
    assert!(lead_row.contains("not started"), "{lead_row}");

    // The tester, in Codex, picked under Harness settings and kept for every session.
    unfold(&mut app);
    let (x, y) = on_row_after(&screen(&app), "ROLES OPEN IN", "Tester", "Codex");
    click(&mut app, (x + 1, y));
    assert_eq!(
        app.settings.team_agents.get("tester").map(String::as_str),
        Some("codex"),
        "kept for every session"
    );
    let (x, y) = on_row(&screen(&app), "Tester", "[Open in Codex]");
    click(&mut app, (x + 1, y));
    assert_eq!(app.dock.sessions.len(), 1);
    assert_eq!(app.dock.sessions[0].name, "Codex");
    let said = heard(&mut app, &file);
    assert!(said.contains("test"), "told its role: {said}");
    let text = screen(&app).text();
    assert!(text.contains("Opened Tester in Codex."), "{text}");
    assert!(!text.contains("[Open in Codex]"), "open already: {text}");
    let grid = screen(&app);
    let tester_row = (team..grid.height())
        .map(|y| grid.row_text(y))
        .find(|row| row.contains("Tester"))
        .unwrap();
    assert!(
        tester_row.contains("free"),
        "what its tab does: {tester_row}"
    );

    // The lead starts through the broker as the harness's lead, not as a tab of Team's.
    press(&mut app, "[Start the lead]");
    assert!(
        screen(&app)
            .text()
            .contains("Starting Claude Code as the lead"),
        "{}",
        screen(&app).text()
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.setup_page.as_ref().unwrap().lead_start.is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "the broker never answered"
        );
        app.poll();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        app.dock.sessions.len(),
        1,
        "no tab of Team's own for the lead"
    );
    let note = &app.setup_page.as_ref().unwrap().team_note;
    assert!(
        note.as_ref().is_some_and(|(n, _)| n.contains("lead")),
        "{note:?}"
    );
}

/// Waits for the broker's answer to starting the lead.
#[cfg(unix)]
fn lead_answered(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.setup_page.as_ref().unwrap().lead_start.is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "the broker never answered"
        );
        app.poll();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Now's Start the lead starts the lead first and opens the harness's other roles only once it
/// has: a lead that doesn't start leaves the reviewer unopened, rather than waiting on work
/// nobody can give it (the person, 13 December 2026: the lead failed, the reviewer started).
/// Now then says the lead failed to start, why and what to do, with Retry the one filled
/// button and the choice to start it in the other agent beside it. Here no broker serves the
/// folder, which is what's said.
#[cfg(unix)]
#[test]
fn a_lead_that_does_not_start_leaves_the_other_roles_unopened() {
    use super::start::tests::stand_in;
    let _home = Home::new();
    let (dir, root) = project();
    approved_with_roles(&root);
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    press(&mut app, "[Start the lead]");
    let text = screen(&app).text();
    assert!(text.contains("Starting Claude Code as the lead"), "{text}");
    let said = app
        .setup_page
        .as_ref()
        .unwrap()
        .team_note
        .clone()
        .unwrap()
        .0;
    assert!(
        said.ends_with("The other roles open once it has started."),
        "{said}"
    );
    assert!(
        app.dock.sessions.is_empty(),
        "nothing opens before the lead"
    );
    // While it starts there's nothing to press again.
    assert!(!text.contains("[Start the lead]"), "{text}");
    assert!(!text.contains("[Retry]"), "{text}");
    lead_answered(&mut app);
    assert!(
        app.dock.sessions.is_empty(),
        "the reviewer wasn't opened without its lead"
    );
    let (said, problem) = app.setup_page.as_ref().unwrap().team_note.clone().unwrap();
    assert!(problem, "said as a problem");
    for words in [
        "The lead didn't start, so Reviewer wasn't opened.",
        "workspace broker didn't answer",
        "then press Retry.",
    ] {
        assert!(said.contains(words), "{words:?} missing: {said}");
    }
    // Now says so, and why, not "Running" in green (13 December 2026).
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Lead failed",
        "failed to start",
        "workspace broker didn't answer",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("Running"), "{text}");
    // Why stands in Now, under the lead, over the next press.
    let (_, now) = place(&grid, "NOW");
    let (_, why) = place(&grid, "workspace broker didn't answer");
    let (_, team) = place(&grid, "TEAM");
    assert!(now < why && why < team, "in Now:\n{text}");
    // Retry, not Pause: nothing runs to pause (14 December 2026).
    assert!(text.contains("[Retry]"), "{text}");
    assert!(text.contains("[Start in Codex]"), "{text}");
    unfold(&mut app);
    assert!(!screen(&app).text().contains("Pause…"));
    // Retry is the one filled action: Start in Codex beside it is quiet, drawn as Move to's is.
    let grid = screen(&app);
    let (rx, ry) = place(&grid, "Retry");
    let (ox, oy) = place(&grid, "Start in Codex");
    let fill = |x, y| grid.cell(x, y).style.fg;
    let (retry_fill, other_fill) = (fill(rx, ry), fill(ox, oy));
    assert_ne!(retry_fill, other_fill, "{}", grid.text());
    let (mx, my) = place(&grid, "Move to Codex");
    assert_eq!(other_fill, fill(mx, my), "Start in is as quiet as Move to");
    // Retry starts the lead again.
    press(&mut app, "[Retry]");
    let text = screen(&app).text();
    assert!(text.contains("Starting Claude Code as the lead"), "{text}");
    assert!(!text.contains("[Retry]"), "{text}");
    lead_answered(&mut app);
}

/// With nothing pinned and nothing out, the page says where the next work comes from: Team,
/// that Open starts the lead and then to tell it what to do in its tab; To assign, that
/// to-dos pinned by the person or the lead show there to assign, not that the lead pins work
/// for the person to give out, which had the lead wait on it (13 December 2026). What the lead
/// pins shows while the page is open, with no need to open it again.
#[cfg(unix)]
#[test]
fn manage_harness_says_where_the_next_work_comes_from_and_shows_it_as_it_is_pinned() {
    let _home = Home::new();
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    app.run(Command::ManageProjectHarness);
    let text = screen(&app).text();
    for words in [
        "Not started",
        "Starts Claude Code, then the other roles.",
        "Nothing waiting to be given out",
        "TO ASSIGN",
        "Nothing to give out yet. Give the lead a to-do from To-dos",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("Running"), "no lead is open: {text}");
    assert!(!text.contains("pins work here"), "{text}");
    assert!(!text.contains("[Give to"), "{text}");
    // The lead pins a to-do from its tab, as its role tells it to.
    let task =
        cellix_review::todos::add(&root, "Calibrate the scale", "lead", "lead", None, "").unwrap();
    crate::harness_revisions::pin(&root, &task, &revision).unwrap();
    app.poll();
    let page = app.setup_page.as_mut().unwrap();
    page.manage_read = Some(std::time::Instant::now() - std::time::Duration::from_secs(3));
    app.poll();
    let text = screen(&app).text();
    for words in [
        "TO ASSIGN",
        "Calibrate the scale",
        "[Give to",
        // Now says it's next, and what it waits for.
        "#1 Calibrate the scale · waits for the lead",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("None pinned yet"), "{text}");
}

/// Work starts two ways, as the person chooses (13 December 2026: "if I want a task to be
/// covered I can assign it explicitly or I can prompt the lead to work on it"): typed to the
/// lead, which needs no to-do and hands parts to the other roles, or a to-do assigned. Role
/// files approval wrote before, saying to pin work and wait for it to be assigned and to take
/// no work that isn't, stay as they are on disk, but the lead's first turn and the roles Team
/// opens are told the new words in their place.
#[cfg(unix)]
#[test]
fn a_harness_starts_from_a_prompt_to_the_lead_or_an_assigned_to_do() {
    use super::start::tests::{heard, stand_in};
    let _home = Home::new();
    let (dir, root) = project();
    approved_with_roles(&root);
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = history.head().unwrap().to_string();
    // The roles as approval wrote them on 8 to 13 December.
    let folder = root.join(".cellix/roles");
    let old_lead = format!(
        "---\nagent: claude\ndescription: leads the harness: implement, remediate\nname: Project lead\n---\n\
         You are the project lead in this project's approved harness, revision {revision}.\n\n\
         To take the work assigned to you:\n\n\
         1. Run `cellix harness native inbox` for your assigned To-do, its attempt and the next action.\n\n\
         When the inbox has nothing for you, find the next work rather than wait. Read the \
         project's plans and progress notes, its open to-dos (`cellix todo list`) and the \
         approved contract, and choose one to three pieces of work that move it on most. Add \
         each with `cellix todo add \"what\"`, which prints its number, say what done looks like \
         with `cellix todo describe N \"…\"`, and pin it to this harness with \
         `cellix harness pin N {revision}`; pin an open to-do that is already there as it is. \
         Then say in a few lines what you pinned and why, and wait: the person gives pinned \
         work out from Manage harness, and it comes to your inbox. Take no work that isn't \
         assigned to you.\n"
    );
    let old_reviewer = "---\nagent: codex\ndescription: harness stage: review\nname: Reviewer\n---\n\
         You are the reviewer role in this project's approved harness.\n\n\
         To take the work assigned to you:\n\n\
         1. Run `cellix harness native inbox` for your assigned To-do.\n\n\
         When the inbox has nothing for you, say so in one line and wait: Cellix tells you \
         here when work is assigned to you. Take no work that isn't assigned to you.\n";
    fs::write(folder.join("lead.md"), &old_lead).unwrap();
    fs::write(folder.join("reviewer.md"), old_reviewer).unwrap();

    // The lead's first turn: both ways, nothing waited on, done reported in one command.
    let turn = crate::harness_revisions::roles::first_turn(&root, &revision).unwrap();
    for words in [
        "You are the project lead",
        "they type it to you here, or they assign you a to-do in Manage harness",
        "Doing the work yourself is usually cheapest",
        "`cellix agent send NAME",
        "To-dos are optional",
        "`cellix harness done N --summary",
        "With nothing assigned and nothing typed to you yet, start nothing",
        "ask the person what to work on: they can tell you here, or assign you a to-do",
    ] {
        assert!(turn.contains(words), "{words:?} missing:\n{turn}");
    }
    assert!(!turn.contains("Take no work that isn't assigned"), "{turn}");
    assert!(
        !turn.contains("and wait: the person gives pinned"),
        "{turn}"
    );

    // The page says both ways, and the reviewer Team opens is told the new words.
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    let file = stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let text = screen(&app).text();
    for words in [
        "Starts Claude Code, then the other roles.",
        "Nothing to give out yet. Give the lead a to-do from To-dos",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // The lead open from its role by hand, as the Agents tab opens it: the reviewer can open.
    let lead = crate::roles::find(&root, None)
        .into_iter()
        .find(|r| r.stem == "lead")
        .unwrap();
    app.start_listed_role("lead", "claude", &lead.prompt);
    heard(&mut app, &file);
    fs::remove_file(&file).unwrap();
    app.poll();
    let text = screen(&app).text();
    assert!(
        text.contains("Tell the lead what to do in its tab, or give it a to-do."),
        "{text}"
    );
    let (x, y) = on_row(&screen(&app), "Reviewer", "[Open in");
    click(&mut app, (x + 1, y));
    let said = heard(&mut app, &file);
    for words in [
        "You are the reviewer role",
        "the lead sends it here",
        "a to-do is assigned to you in the harness",
        "`cellix harness done N --summary",
    ] {
        assert!(said.contains(words), "{words:?} missing: {said}");
    }
    assert!(!said.contains("Take no work that isn't assigned"), "{said}");
    // The files are the person's, never written over.
    assert_eq!(
        fs::read_to_string(folder.join("lead.md")).unwrap(),
        old_lead
    );
    assert_eq!(
        fs::read_to_string(folder.join("reviewer.md")).unwrap(),
        old_reviewer
    );
}

/// Manage harness lists the work pinned to the approved harness under To assign, and its
/// Assign… asks in the foot who takes it, with no reason to type: the lead's session, which
/// has to be open first. (Giving it out needs sessions the broker holds, which the real
/// binary's test, `a_pinned_to_do_is_given_to_the_lead_from_manage_harness`, has.)
#[cfg(unix)]
#[test]
fn manage_harness_asks_who_takes_the_work_pinned_to_it() {
    use super::start::tests::stand_in;
    let _home = Home::new();
    let (dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
    let task =
        cellix_review::todos::add(&root, "Calibrate the scale", "you", "you", None, "").unwrap();
    crate::harness_revisions::pin(&root, &task, &revision).unwrap();
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let text = screen(&app).text();
    for words in ["TO ASSIGN", "Calibrate the scale", "[Give to"] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Who takes it: the lead, as its Give says.
    let grid = screen(&app);
    let row = grid.row_text(place_after(&grid, "TO ASSIGN", "Calibrate the scale").1);
    assert!(row.contains("[Give to Claude Code ▾]"), "{row}");
    // Nobody leads yet: starting the lead records who does.
    press(&mut app, "[Give to");
    let text = screen(&app).text();
    assert!(
        text.contains("Start the lead first: starting it records"),
        "{text}"
    );
    assert!(app.setup_page.as_ref().unwrap().ask.is_none());
    // Claude Code recorded as the lead, as starting it records: still nobody's open to take it.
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
    press(&mut app, "[Give to");
    let text = screen(&app).text();
    assert!(text.contains("Start the lead first: Claude Code"), "{text}");
    assert!(app.setup_page.as_ref().unwrap().ask.is_none());
    // A Claude Code session open, the lead's agent: asked, with no box for a reason.
    let (x, y) = on_row(&screen(&app), "Tester", "[Open in Claude Code]");
    click(&mut app, (x + 1, y));
    assert_eq!(app.dock.sessions.len(), 1);
    let name = app.dock.sessions[0].called().unwrap().to_string();
    press(&mut app, "[Give to");
    let text = screen(&app).text();
    // The tab as the person knows it, not the name Cellix gave it.
    assert!(
        text.contains("Give “Calibrate the scale” to the Tester tab?"),
        "{text}"
    );
    assert!(!text.contains(&name), "{name}: {text}");
    assert!(
        text.contains("The Tester tab is told to start on it."),
        "{text}"
    );
    assert!(!text.contains("Why"), "no reason to give: {text}");
    // Escape lets it go, giving nothing out.
    key(&mut app, Key::Esc);
    assert!(app.setup_page.as_ref().unwrap().ask.is_none());
    assert!(
        crate::harness_revisions::scheduler::for_task(&root, &task)
            .unwrap()
            .is_none()
    );
}

/// To assign lists the pinned work in the order it was made, each with its number, as the lead
/// names it, and says what Assign came to under its rows, where it was pressed. The person, 13
/// December 2026: the lead made #1 and #2, said "Assign #1 first", and the top row's Assign…
/// gave out #2, which waits on #1: the pins are kept by id, and #2's sorted first. #1 then
/// couldn't go out beside it, said only at the page's top. Assign read as doing nothing. The
/// to-dos here have that project's ids.
#[cfg(unix)]
#[test]
fn to_assign_lists_work_as_it_was_made_and_says_under_it_what_assign_came_to() {
    use super::start::tests::stand_in;
    let _home = Home::new();
    let (dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
    for (id, text) in [
        ("ff6f8ec83c0", "Merge the finished milestone"),
        ("2e550b04f0", "Build the next milestone"),
    ] {
        let new = cellix_review::todos::New {
            text,
            owner: "Claude Code",
            source: "agent:Claude Code",
            parent: None,
            active: "",
            description: "",
            comment: None,
            priority: Default::default(),
        };
        cellix_review::todos::add_as(&root, id, new).unwrap();
        crate::harness_revisions::pin(&root, id, &revision).unwrap();
    }
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let grid = screen(&app);
    let (_, first) = place_after(&grid, "TO ASSIGN", "#1 Merge the finished milestone");
    let (_, second) = place_after(&grid, "TO ASSIGN", "#2 Build the next milestone");
    assert_eq!(second, first + 1, "in the order made:\n{}", grid.text());
    let (x, y) = on_row_after(&grid, "TO ASSIGN", "#1 Merge", "[Give to");
    // Nobody leads yet: said under the rows, not at the page's top.
    click(&mut app, (x + 1, y));
    let grid = screen(&app);
    let (_, said) = place(&grid, "Start the lead first");
    assert!(said > second, "under To assign's rows:\n{}", grid.text());
    assert!(app.setup_page.as_ref().unwrap().note.is_none());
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
    let (x, y) = on_row(&screen(&app), "Tester", "[Open in Claude Code]");
    click(&mut app, (x + 1, y));
    // The top row's Assign… asks about #1, the work it stands beside.
    let (x, y) = on_row_after(&screen(&app), "TO ASSIGN", "#1 Merge", "[Give to");
    click(&mut app, (x + 1, y));
    let text = screen(&app).text();
    assert!(
        text.contains("Give “Merge the finished milestone” to the Tester tab?"),
        "{text}"
    );
    // Refused (the stand-in isn't a session the broker holds): the question goes, and why is
    // said under the rows, as a problem.
    press(&mut app, "[Give]");
    let page = app.setup_page.as_ref().unwrap();
    assert!(page.ask.is_none(), "the question went");
    let (said, problem) = page.work_note.clone().unwrap();
    assert!(problem && said.starts_with("Not assigned"), "{said}");
    let grid = screen(&app);
    let (_, second) = place_after(&grid, "TO ASSIGN", "#2 Build the next milestone");
    let (_, said) = place(&grid, "Not assigned");
    assert!(said > second, "under To assign's rows:\n{}", grid.text());
    assert!(!grid.text().contains("Give “"), "{}", grid.text());
}

/// Manage harness says what it means in the person's words (to-do #60, 13 December 2026):
/// when the harness was approved, not its revision's hash; an agent nobody reported on as
/// availability unknown; how many to-dos are done, not "pinned to-dos"; and Assign's question
/// says the tab is told to start, with no "harness inbox".
#[cfg(unix)]
#[test]
fn manage_harness_says_things_in_plain_words() {
    use super::start::tests::stand_in;
    let _home = Home::new();
    let (dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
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
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let (x, y) = on_row(&screen(&app), "Tester", "[Open in Claude Code]");
    click(&mut app, (x + 1, y));
    press(&mut app, "[Give to");
    unfold(&mut app);
    let text = screen(&app).text();
    for words in [
        "approved today",
        "availability unknown",
        "Done 0 of 1",
        "The Tester tab is told to start on it.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    for gone in [
        "approved at revision",
        &revision[..12],
        "not reported",
        "pinned to-dos",
        "harness inbox",
    ] {
        assert!(!text.contains(gone), "{gone:?} shown:\n{text}");
    }
}

/// Work pinned to wait on another to-do (`cellix harness pin N REV --after M`) is listed after
/// it, says so ("after #2"), and isn't given out first: Assign… says what it waits on instead
/// of asking (to-do #62; in adpilot #2 went out before the #1 it needed, 13 December 2026).
#[cfg(unix)]
#[test]
fn to_assign_puts_work_after_what_it_waits_on_and_refuses_it_until_then() {
    let _home = Home::new();
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
    let build =
        cellix_review::todos::add(&root, "Build the next milestone", "you", "you", None, "")
            .unwrap();
    let merge = cellix_review::todos::add(
        &root,
        "Merge the finished milestone",
        "you",
        "you",
        None,
        "",
    )
    .unwrap();
    // #1 needs #2 done first.
    crate::harness_revisions::pin_after(&root, &build, &revision, &["2"]).unwrap();
    crate::harness_revisions::pin(&root, &merge, &revision).unwrap();
    // Waiting on itself, or on a to-do there isn't, is refused.
    assert!(crate::harness_revisions::pin_after(&root, &merge, &revision, &["2"]).is_err());
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    app.run(Command::ManageProjectHarness);
    let grid = screen(&app);
    let (_, first) = place_after(&grid, "TO ASSIGN", "#2 Merge the finished milestone");
    let (_, second) = place_after(&grid, "TO ASSIGN", "#1 Build the next milestone · after #2");
    assert_eq!(
        second,
        first + 1,
        "after what it waits on:\n{}",
        grid.text()
    );
    let (x, y) = on_row_after(&grid, "TO ASSIGN", "#1 Build", "[Give to");
    click(&mut app, (x + 1, y));
    let page = app.setup_page.as_ref().unwrap();
    assert!(page.ask.is_none(), "not asked about");
    let text = screen(&app).text();
    assert!(
        text.contains("#1 waits on #2, not done yet. Give that first"),
        "{text}"
    );
    // What it waits on goes on as before.
    let (x, y) = on_row_after(&screen(&app), "TO ASSIGN", "#2 Merge", "[Give to");
    click(&mut app, (x + 1, y));
    assert!(
        screen(&app).text().contains("Start the lead first"),
        "{}",
        screen(&app).text()
    );
}

#[cfg(unix)]
#[test]
fn manage_changes_the_agents_role_marks_and_next_launch_only() {
    use super::start::tests::{heard, stand_in};
    let _home = Home::new();
    let (dir, root) = project();
    approved_with_roles(&root);
    let path = root.join(".cellix/roles/reviewer.md");
    // A personal edit to the generated role. Gemini also avoids installing Claude's plugin.
    let original = fs::read_to_string(&path)
        .unwrap()
        .replace("agent: claude", "agent: gemini");
    fs::write(&path, &original).unwrap();
    let mut app = App::new(root, (200, 60));
    app.agents.pretend_installed(&["claude", "codex", "gemini"]);
    let file = stand_in(&mut app, dir.path(), "first");
    app.run(Command::ListAgents);
    let pane = |app: &App, words: &str| {
        let grid = screen(app);
        let x = app.dock_area().unwrap().x;
        (0..grid.height())
            .find_map(|y| {
                let row: String = grid.row_text(y).chars().skip(x.into()).collect();
                let at = row.find(words)?;
                Some((x + row[..at].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("missing {words} in Agents:\n{}", grid.text()))
    };
    let first = pane(&app, "✦ Reviewer");
    click(&mut app, (first.0 + 2, first.1));
    assert!(heard(&mut app, &file).contains("the reviewer role"));
    let serial = app.dock.sessions[0].serial();
    app.run(Command::ListAgents);
    app.run(Command::ManageProjectHarness);
    unfold(&mut app);
    let (x, y) = on_row_after(&screen(&app), "ROLES OPEN IN", "Reviewer", "Codex");
    click(&mut app, (x + 1, y));
    pane(&app, "⬡ Reviewer");
    press(&mut app, "[Move to Codex…]");
    typed(&mut app, "Claude Code is over its limit");
    key(&mut app, Key::Enter);
    pane(&app, "⬡ Project lead");
    pane(&app, "Lead Codex · revision");
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert_eq!(app.dock.sessions.len(), 1);
    let live = &app.dock.sessions[0];
    assert_eq!(live.serial(), serial);
    assert_eq!(live.name, "Gemini CLI");
    assert!(!live.exited);

    // Rebuilding the list must keep the selection and launch what the mark promises.
    press(&mut app, "[Close]");
    app.run(Command::ListAgents); // hide
    app.run(Command::ListAgents); // reopen
    let file = stand_in(&mut app, dir.path(), "next");
    let (x, y) = pane(&app, "⬡ Reviewer");
    click(&mut app, (x + 2, y));
    assert_eq!(app.dock.sessions[1].name, "Codex");
    assert!(heard(&mut app, &file).contains("the reviewer role"));
}

/// Manage harness says what goes on now on top, under its title, with one button for the next
/// press (to-do #61): with nobody leading yet, the lead and that it isn't started, the next
/// to-do and that it waits for the lead, and Start the lead, filled; once the lead's tab is
/// open, that it's free, the way to its tab, and Give #1 to the lead, which asks in the foot
/// as To assign's press does. The rest is folded under Harness settings until pressed.
#[cfg(unix)]
#[test]
fn manage_harness_says_what_goes_on_now_and_the_one_press_next() {
    use super::start::tests::{heard, stand_in};
    let _home = Home::new();
    let (dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
    crate::harness_revisions::roles::write(&root, &revision).unwrap();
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
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    let file = stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let grid = screen(&app);
    let text = grid.text();
    let (_, title) = place(&grid, "Manage invoice-import");
    let (_, now) = place(&grid, "NOW");
    let (_, team) = place(&grid, "TEAM");
    assert!(title < now && now < team, "Now on top:\n{text}");
    for words in [
        "Not started",
        "Lead",
        "not started",
        "#1 Calibrate the scale · waits for the lead",
        "Starts Claude Code, then the other roles.",
        "[Start the lead]",
        "HARNESS SETTINGS",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    let (_, lead_row) = on_row(&grid, "Lead", "Claude Code");
    assert!(lead_row > now && lead_row < team, "{text}");
    // Start the lead is the page's one filled button.
    let (x, y) = place(&grid, "Start the lead]");
    assert_eq!(grid.cell(x, y).style.fg, app.view.theme.button_text);
    for quiet in ["[Close]", "[Give to"] {
        let (x, y) = place(&grid, quiet);
        assert_ne!(
            grid.cell(x + 1, y).style.fg,
            app.view.theme.button_text,
            "{quiet}"
        );
    }
    assert!(!text.contains("WHO LEADS"), "folded: {text}");

    // The lead open, from its role: free, with the way to its tab and the next press.
    let lead = crate::roles::find(&root, None)
        .into_iter()
        .find(|r| r.stem == "lead")
        .expect("the lead's role");
    app.start_listed_role("lead", "claude", &lead.prompt);
    heard(&mut app, &file);
    app.poll();
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Running",
        "free",
        "Go to its tab",
        "#1 Calibrate the scale · ready",
        "The lead is free.",
        "[Give #1 to the lead]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("[Start the lead]"), "{text}");
    let (x, y) = place(&grid, "Give #1 to the lead]");
    assert_eq!(
        grid.cell(x, y).style.fg,
        app.view.theme.button_text,
        "filled"
    );
    // Go to its tab brings the lead's tab to the front.
    app.dock.active = None;
    press(&mut app, "Go to its tab");
    assert_eq!(app.dock.active, Some(0));
    assert!(app.dock.open);
    // Give asks in the foot, as To assign's press does, naming the tab as the person knows it.
    press(&mut app, "[Give #1 to the lead]");
    let text = screen(&app).text();
    assert!(
        text.contains("Give “Calibrate the scale” to the Project lead tab?"),
        "{text}"
    );
    key(&mut app, Key::Esc);

    // Harness settings unfold and fold again with a press.
    unfold(&mut app);
    let text = screen(&app).text();
    for words in [
        "WORK",
        "[Pause…]",
        "WHO LEADS",
        "AGENTS IT CAN USE",
        "[Remove…]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    press(&mut app, "HARNESS SETTINGS");
    let text = screen(&app).text();
    assert!(!text.contains("WHO LEADS"), "{text}");
    assert!(
        text.contains("Pause, pace, who leads, agents it can use"),
        "{text}"
    );
}

/// What an agent reports wrong (`cellix harness report`) shows under Now, with who said it,
/// when and about which to-do, until the person clears it; and Harness settings' Pace and
/// Time limit change what an agent given work is told from then on (to-do #123).
#[cfg(unix)]
#[test]
fn manage_harness_shows_what_agents_report_and_sets_the_pace() {
    use crate::harness_revisions::pace::{Mode, Pace};
    let _home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    crate::harness_revisions::problems::report(
        &root,
        "claude-2",
        Some("3"),
        "data/prices-2026.csv isn't in the repository",
    )
    .unwrap();
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    app.run(Command::ManageProjectHarness);
    let text = screen(&app).text();
    for words in [
        "REPORTED BY AGENTS",
        "claude-2 · ",
        "· about #3",
        "data/prices-2026.csv isn't in the repository",
        "[Clear]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Under Now, where the person looks first, and above Team.
    let at = |words: &str| {
        text.find(words)
            .unwrap_or_else(|| panic!("{words}:\n{text}"))
    };
    assert!(at("NOW") < at("REPORTED BY AGENTS"), "{text}");
    assert!(at("REPORTED BY AGENTS") < at("TEAM"), "{text}");
    press(&mut app, "[Clear]");
    let text = screen(&app).text();
    assert!(!text.contains("REPORTED BY AGENTS"), "{text}");
    let history = crate::harness_revisions::History::read(&root).unwrap();
    assert!(history.open_problems().is_empty());

    // The pace: the time the work needs, no limit, until the person picks.
    unfold(&mut app);
    let text = screen(&app).text();
    for words in [
        "Pace",
        "Take the time needed",
        "Finish fast",
        "Time limit",
        "None",
        "4 h",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    press(&mut app, "Finish fast");
    let spot = on_row(&screen(&app), "Time limit", "2 h");
    click(&mut app, spot);
    let pace = crate::harness_revisions::History::read(&root)
        .unwrap()
        .pace();
    assert_eq!(
        pace,
        Pace {
            mode: Mode::Fast,
            limit_minutes: Some(120)
        }
    );
    // An agent given work is told it with the work.
    let revision = crate::harness_revisions::History::read(&root)
        .unwrap()
        .head()
        .unwrap()
        .to_string();
    let task =
        cellix_review::todos::add(&root, "Weigh the sample", "you", "you", None, "").unwrap();
    crate::harness_revisions::pin(&root, &task, &revision).unwrap();
    let note = crate::harness_revisions::manage::assigned_note(&root, &task).unwrap();
    for words in [
        "The person assigned you #",
        "“Weigh the sample”, in the harness.",
        "the person wants this finished fast",
        "Plan for 2 h in all.",
        "`cellix harness done ",
    ] {
        assert!(note.contains(words), "{words:?} missing:\n{note}");
    }
    // And back to the time it needs, the limit kept.
    press(&mut app, "Take the time needed");
    let pace = crate::harness_revisions::History::read(&root)
        .unwrap()
        .pace();
    assert_eq!(pace.mode, Mode::Thorough);
    assert_eq!(pace.limit_minutes, Some(120));
}

/// To assign's rows carry Give: one press asks in the foot as Assign… did, to the session the
/// harness picks; its ▾ offers the harness's lead, which picks the role, a new agent of each
/// kind installed, and the tabs open, and the lead picked there asks the same question.
#[cfg(unix)]
#[test]
fn to_assigns_give_offers_the_harness_and_anyone_else() {
    use super::start::tests::stand_in;
    let _home = Home::new();
    let (dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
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
    let mut app = App::new(root.clone(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    stand_in(&mut app, dir.path(), "agent");
    app.run(Command::ManageProjectHarness);
    let (x, y) = on_row(&screen(&app), "Tester", "[Open in Claude Code]");
    click(&mut app, (x + 1, y));
    let grid = screen(&app);
    let (_, row) = place_after(&grid, "TO ASSIGN", "#1 Calibrate the scale");
    let text = grid.row_text(row);
    assert!(text.contains("[Give to Claude Code ▾]"), "{text}");
    assert!(!grid.text().contains("Assign…"), "{}", grid.text());
    let lower = grid.text().to_lowercase();
    assert!(
        !lower.contains(" pin"),
        "no pin on screen:\n{}",
        grid.text()
    );
    // Its ▾: the harness's lead, new agents, the open tab.
    let (x, y) = on_row_after(&grid, "TO ASSIGN", "#1 Calibrate", "▾]");
    click(&mut app, (x, y));
    let crate::app::Overlay::Menu(menu) = &app.view.overlay else {
        panic!("no menu:\n{}", screen(&app).text());
    };
    let labels = menu.labels();
    for words in ["Open tabs", "New", "Codex", "Harness", "The lead"] {
        assert!(labels.iter().any(|l| l == words), "{words:?}: {labels:?}");
    }
    let text = screen(&app).text();
    assert!(text.contains("picks the role"), "{text}");
    // The lead, picked there: asked in the foot as the one press asks.
    let grid = screen(&app);
    let y = (0..grid.height())
        .rfind(|y| grid.row_text(*y).contains("picks the role"))
        .unwrap();
    let text = grid.row_text(y);
    let x = text[..text.find("The lead").unwrap()].chars().count() as u16;
    click(&mut app, (x + 1, y));
    let text = screen(&app).text();
    assert!(
        text.contains("Give “Calibrate the scale” to the Tester tab?"),
        "{text}"
    );
    assert!(text.contains("[Give]"), "{text}");
}

#[test]
fn the_project_objective_has_room_below_descenders() {
    use cellix_render::{FontMeasure, RegionKind, UNIT};
    let _home = Home::new();
    let (_dir, root) = project();
    let mut app = App::new(root, (90, 50));
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    app.run(Command::SetupProjectHarness);
    typed(&mut app, "Reconcile the ledger");
    let grid = screen(&app);
    let (_, row) = place(&grid, "Reconcile the ledger");
    let bounds = grid
        .regions()
        .iter()
        .find(|r| r.kind == RegionKind::Field && r.bounds.y / UNIT == i32::from(row))
        .expect("project objective")
        .bounds;
    // In a 50 px row a field shared with adjacent controls is only
    // 39 px tall. The g in ledger then has 5 px left under it.
    assert_eq!(bounds.h, UNIT);
}

/// Entering Manage during a slow account check must neither lose the
/// answer nor offer another start. Resolve the approval after switching.
#[cfg(unix)]
#[test]
fn manage_keeps_the_pending_start_and_offers_the_matching_recovery_action() {
    use crate::{ask::Cli, harness_revisions::lead_start};
    let _home = Home::new();
    for (reason, action) in [
        (
            "this start path cannot verify the approved model pin",
            "Open Agents",
        ),
        ("A harness lead tab is already open", "Open Agents"),
        (
            "the native agent is disabled in Cellix settings",
            "Open Settings",
        ),
        (
            "a native subscription login was not confirmed",
            "Open terminal",
        ),
        (
            "ANTHROPIC_API_KEY is set: provider credential or endpoint override conflicts with subscription-only launch",
            "Open terminal",
        ),
    ] {
        let (_dir, root) = project();
        approved_with_roles(&root);
        let mut app = App::new(root, (150, 60));
        app.agents.pretend_installed(&["claude", "codex"]);
        app.run(Command::SetupProjectHarness);
        let (send, heard) = std::sync::mpsc::channel();
        app.setup_page.as_mut().unwrap().lead_start = Some(heard);
        press(&mut app, "[Manage harness]");
        let text = screen(&app).text();
        assert!(
            text.contains("Starting") && !text.contains("[Start the lead]"),
            "{text}"
        );
        app.run(Command::ManageProjectHarness);
        assert!(screen(&app).text().contains("Starting"));
        send.send(Err(lead_start::issue(reason, Cli::Claude)))
            .unwrap();
        lead_answered(&mut app);
        let text = screen(&app).text();
        assert!(text.contains(action) && text.contains("[Retry]"), "{text}");
        assert!(app.dock.sessions.is_empty());
        press(&mut app, action);
        match action {
            "Open Agents" => assert!(app.dock.showing(super::Front::Agents)),
            "Open Settings" => assert!(app.settings_page.is_some()),
            _ => assert!(app.dock.sessions.iter().any(|s| s.shell)),
        }
    }
}

/// A start that can't be told either way is never said to have failed, in Manage harness or beside
/// the approval: it says the lead may be running, why, and what helps (claude-1).
#[cfg(unix)]
#[test]
fn a_lead_that_may_run_is_never_said_to_have_failed() {
    use crate::{ask::Cli, harness_revisions::lead_start};
    let _home = Home::new();
    for managed in [true, false] {
        let (_dir, root) = project();
        approved_with_roles(&root);
        let mut app = App::new(root, (150, 60));
        app.agents.pretend_installed(&["claude", "codex"]);
        app.run(if managed {
            Command::ManageProjectHarness
        } else {
            Command::SetupProjectHarness
        });
        let (send, heard) = std::sync::mpsc::channel();
        app.setup_page.as_mut().unwrap().lead_start = Some(heard);
        let why = "Launch of harness-lead-0123456789ab is unconfirmed";
        send.send(Err(lead_start::issue(why, Cli::Claude))).unwrap();
        lead_answered(&mut app);
        // Without the marks at a row's edge, so words that wrap read whole.
        let text: String = (screen(&app).text().chars())
            .filter(|c| !matches!(u32::from(*c), 0xE000..=0xF8FF | 0xF0000..=0x10FFFF))
            .collect();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for words in ["ay be running", "restart the computer", "Open Agents"] {
            assert!(
                text.contains(words),
                "{managed}: {words:?} missing:\n{text}"
            );
        }
        for words in ["didn't start", "failed", "Running"] {
            assert!(!text.contains(words), "{managed}: {words:?}:\n{text}");
        }
    }
}

/// Beside the approval, a lead that may be running is said in the colour Manage harness has for
/// it, and one that didn't start in an error's (claude-1).
#[cfg(unix)]
#[test]
fn a_lead_that_may_run_isnt_said_as_an_error_beside_the_approval() {
    use crate::{ask::Cli, harness_revisions::lead_start, setup_page::guess_colour};
    let _home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    let mut app = App::new(root, (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    app.run(Command::SetupProjectHarness);
    let (amber, error) = (guess_colour(&app.view.theme), app.view.theme.error);
    assert_ne!(amber, error);
    for (why, words, colour) in [
        (
            "Launch of harness-lead-0123456789ab is unconfirmed",
            "The lead may be running",
            amber,
        ),
        ("native_output_unavailable", "The lead didn't start", error),
    ] {
        let (send, heard) = std::sync::mpsc::channel();
        app.setup_page.as_mut().unwrap().lead_start = Some(heard);
        send.send(Err(lead_start::at_approval(why, Cli::Claude)))
            .unwrap();
        lead_answered(&mut app);
        let grid = screen(&app);
        let (x, y) = place(&grid, words);
        assert_eq!(grid.cell(x, y).style.fg, colour, "{words}");
    }
}

/// Manage harness for a lead in `lead`, whose start then failed, said as `why`.
#[cfg(unix)]
fn after_a_failed_start(root: &Path, lead: &str, why: &str) -> App {
    use crate::harness_revisions::leadership::{self, Action, Request};
    use crate::harness_revisions::{lead_start, manage};
    let read = manage::read(root).unwrap();
    if read.lead.as_deref() != Some(lead) || !read.lead_recorded {
        leadership::record(
            root,
            Request {
                expected_sequence: read.sequence,
                approved_revision: read.revision,
                request_id: "test-lead".into(),
                action: Action::Transfer {
                    provider: lead.into(),
                },
                reason: "The test's lead".into(),
            },
        )
        .unwrap();
    }
    let mut app = App::new(root.to_path_buf(), (150, 60));
    app.agents.pretend_installed(&["claude", "codex"]);
    app.run(Command::ManageProjectHarness);
    let (send, heard) = std::sync::mpsc::channel();
    app.setup_page.as_mut().unwrap().lead_start = Some(heard);
    let cli = crate::ask::Cli::from_setting(lead).unwrap();
    send.send(Err(lead_start::issue(why, cli))).unwrap();
    lead_answered(&mut app);
    app
}

/// While the lead may be running, its start in the other agent isn't offered, whichever leads:
/// it would be refused. One that's known not to have started offers it (claude-1).
#[cfg(unix)]
#[test]
fn a_lead_that_may_run_is_offered_in_no_other_agent() {
    let _home = Home::new();
    for (lead, other) in [("claude", "Codex"), ("codex", "Claude Code")] {
        let (_dir, root) = project();
        approved_with_roles(&root);
        let other = format!("[Start in {other}]");
        for (why, offered) in [
            ("native_output_unavailable", true),
            ("Launch of harness-lead-0123456789ab is unconfirmed", false),
        ] {
            let text = screen(&after_a_failed_start(&root, lead, why)).text();
            assert!(text.contains("[Retry]"), "{lead}: {text}");
            assert_eq!(text.contains(&other), offered, "{lead}, {why}: {text}");
        }
    }
}

/// Start in the other agent moves the lead only where that start isn't refused: another window
/// may have opened one since this page said its own failed. The question stays, with why; the
/// lead moves once nothing stands in the way (claude-1).
#[cfg(unix)]
#[test]
fn a_start_thats_refused_never_moves_the_lead() {
    use crate::harness_revisions::{lead_start, manage};
    let _home = Home::new();
    let (_dir, root) = project();
    approved_with_roles(&root);
    let leads = || manage::read(&root).unwrap().lead;
    let mut app = after_a_failed_start(&root, "claude", "native_output_unavailable");
    press(&mut app, "[Start in Codex]");
    lead_start::leave_opening(&root, crate::ask::Cli::Claude);
    press(&mut app, "[Move the lead]");
    let page = app.setup_page.as_ref().unwrap();
    let (said, problem) = page.note.clone().unwrap();
    assert!(
        problem && said.contains("Not moved: the lead may be running"),
        "{said}"
    );
    assert!(page.ask.is_some() && page.lead_start.is_none());
    assert_eq!(leads().as_deref(), Some("claude"));
    // Now says what's known since, under the question and once it's let go.
    let now_says_so = |app: &App| {
        let text = screen(app).text();
        for words in ["Lead unclear", "may be running", "[Retry]", "[Open Agents]"] {
            assert!(text.contains(words), "{words:?} missing:\n{text}");
        }
        for words in ["failed", "didn't start.", "Start in"] {
            assert!(!text.contains(words), "{words:?}:\n{text}");
        }
    };
    now_says_so(&app);
    press(&mut app, "[Cancel]");
    assert!(app.setup_page.as_ref().unwrap().ask.is_none());
    now_says_so(&app);

    // Paused by another process as the question stands: nothing moves either.
    let (_dir, root) = project();
    approved_with_roles(&root);
    let mut app = after_a_failed_start(&root, "claude", "native_output_unavailable");
    press(&mut app, "[Start in Codex]");
    crate::harness_revisions::run_control::record(&root, "elsewhere", "Not now", None).unwrap();
    press(&mut app, "[Move the lead]");
    let page = app.setup_page.as_ref().unwrap();
    let (said, _) = page.note.clone().unwrap();
    assert!(said.contains("Not moved: the harness is paused"), "{said}");
    assert!(page.ask.is_some() && page.lead_start.is_none());
    assert_eq!(manage::read(&root).unwrap().lead.as_deref(), Some("claude"));

    let (_dir, root) = project();
    approved_with_roles(&root);
    let mut app = after_a_failed_start(&root, "claude", "native_output_unavailable");
    press(&mut app, "[Start in Codex]");
    // This start is a real one: only a broker looks for an agent's program, or runs it, and
    // this folder has none, so it never comes to the person's own Codex.
    assert!(!cellix_agent::socket_path(&root).exists());
    press(&mut app, "[Move the lead]");
    let read = manage::read(&root).unwrap();
    assert_eq!(read.lead.as_deref(), Some("codex"));
    assert!(app.setup_page.as_ref().unwrap().lead_start.is_some());
    lead_answered(&mut app);
    let (said, _) = app.setup_page.as_ref().unwrap().team_note.clone().unwrap();
    assert!(said.contains("workspace broker didn't answer"), "{said}");
    let launch = lead_start::inspect(&root).unwrap()["launch"].clone();
    assert_eq!(launch["state"], "requested", "taken up by a broker");
    assert!(app.dock.sessions.is_empty());
}

/// A recorded approval that can't be used, as one from before a restart that changed its
/// folder's disk number, says so on the setup page with the way out, where a harness never
/// approved says nothing of the kind; and Give still offers the harness, saying why it can't
/// take the work rather than leaving it off the menu (#163).
#[cfg(unix)]
#[test]
fn a_refused_approval_is_told_from_none_on_the_page_and_in_give() {
    let _home = Home::new();
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let words = |app: &App| {
        screen(app)
            .text()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    // Never approved: a draft, nothing refused.
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::SetupProjectHarness);
    let text = words(&app);
    assert!(text.contains("Draft saved, not approved"), "{text}");
    assert!(!text.contains("can't be used"), "{text}");
    key(&mut app, Key::Esc);

    let history = crate::harness_revisions::History::read(&root).unwrap();
    crate::harness_setup::activate(&root, &history, proposal).unwrap();
    crate::harness_revisions::as_after_a_restart(&root);
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::SetupProjectHarness);
    let text = words(&app);
    // The fact, then why and the way on, which names no command and no button's words (the
    // ui-expert's review of #163's pictures); its tag says so too, not that nothing was
    // approved.
    // Read without the marks the screen's text has at a row's edge (private-use glyphs), so
    // a sentence that wraps reads whole wherever it breaks.
    let plain: String = text
        .chars()
        .filter(|c| !matches!(u32::from(*c), 0xE000..=0xF8FF | 0xF0000..=0x10FFFF))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        plain.contains(
            "The approval for invoice-import can't be used. The folder's disk ID changed since \
             it was approved, which a Mac restart can do, so Cellix can't tell it's the same \
             folder. Set it aside at the foot, then approve the harness again."
        ),
        "{plain}"
    );
    assert!(!text.contains("cellix harness set-aside"), "{text}");
    assert!(text.contains("Approval can't be used"), "{text}");
    assert!(!text.contains("Draft saved, not approved"), "{text}");
    key(&mut app, Key::Esc);

    // Give: the harness is offered, and choosing it says why it can't take the work.
    let task =
        cellix_review::todos::add(&root, "Calibrate the scale", "you", "you", None, "").unwrap();
    let giving = crate::give::Giving::Todo(task);
    let labels: Vec<String> = app
        .give_items(&giving)
        .iter()
        .map(|item| item.label.to_string())
        .collect();
    assert!(labels.iter().any(|l| l == "The lead"), "{labels:?}");
    app.give(giving, crate::give::GiveTo::Lead);
    let said = app.message.borrow().clone();
    assert!(
        said.starts_with("Not given to the harness: this workspace's approval can't be used: the folder's disk ID changed"),
        "{said}"
    );
    crate::harness_revisions::as_before_a_restart();
}

/// A recorded approval that can't be matched to its folder is set aside from the Review with
/// one press, in Approve's place, which asks in the foot first: Enter there cancels, as its
/// Cancel has the keyboard, and no letter arms it. Set aside, the record is kept with the
/// others removed, and the harness is approved again (#163).
#[cfg(unix)]
#[test]
fn a_refused_approval_is_set_aside_with_one_press_and_approved_again() {
    let _home = Home::new();
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    crate::harness_setup::activate(&root, &history, proposal).unwrap();
    crate::harness_revisions::as_after_a_restart(&root);
    let words = |app: &App| {
        screen(app)
            .text()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::SetupProjectHarness);
    let text = words(&app);
    assert!(text.contains("[Set aside old approval]"), "{text}");
    assert!(!text.contains("[Approve]"), "{text}");
    let asked = "Set aside the old approval for invoice-import?";
    // No letter arms it.
    typed(&mut app, "sS");
    assert!(!words(&app).contains(asked));
    // It has the keyboard, as the only way on; Enter there only asks, and Enter at the
    // question cancels, its Cancel having the keyboard.
    assert_eq!(app.setup_page.as_ref().unwrap().focus, Some(Hit::SetAside));
    key(&mut app, Key::Enter);
    let text = words(&app);
    assert!(text.contains(asked), "{text}");
    assert!(
        text.contains(
            "The old record is kept with removed harnesses, and nothing in it is trusted. Any \
             agent it gave work to must have stopped. Then approve the harness again."
        ),
        "{text}"
    );
    key(&mut app, Key::Enter);
    assert!(!words(&app).contains(asked));
    assert!(
        crate::harness_revisions::refusal(&root).is_some(),
        "cancelled: still there"
    );
    // Confirmed: set aside, and approved again.
    press(&mut app, "[Set aside old approval]");
    press(&mut app, "[Set aside]");
    let text = words(&app);
    assert!(
        text.contains(
            "The old approval is set aside, kept with removed harnesses. Approve the harness again."
        ),
        "{text}"
    );
    assert!(!text.contains("can't be used"), "{text}");
    assert!(crate::harness_revisions::refusal(&root).is_none());
    press(&mut app, "[Approve]");
    let text = words(&app);
    assert!(text.contains("Approved."), "{text}");
    let history = crate::harness_revisions::History::read(&root).unwrap();
    assert_eq!(history.revisions.len(), 1);
    crate::harness_revisions::as_before_a_restart();
}

/// A workspace whose recorded approval is one from before #163, read as after a restart: the
/// Review opened on it, with Set aside old approval in Approve's place.
#[cfg(unix)]
fn refused_review() -> (Home, TempDir, PathBuf, App) {
    let home = Home::new();
    let (dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        Some("claude"),
    )
    .unwrap();
    harness::save(&root, &proposal).unwrap();
    let history = crate::harness_revisions::History::read(&root).unwrap();
    crate::harness_setup::activate(&root, &history, proposal).unwrap();
    crate::harness_revisions::as_after_a_restart(&root);
    let mut app = App::new(root.clone(), (150, 60));
    app.run(Command::SetupProjectHarness);
    (home, dir, root, app)
}

/// A double click on Set aside old approval asks with its first click, and its second, which
/// lands on Set aside, doesn't set the approval aside: it's said, and the question stays for
/// a press of its own (claude-review's review of the press).
#[cfg(unix)]
#[test]
fn a_double_click_never_sets_an_approval_aside() {
    let (_home, _dir, root, mut app) = refused_review();
    let grid = screen(&app);
    let (start, y) = place(&grid, "[Set aside old approval]");
    // Its right end, where the question's Set aside stands once it's asked.
    let x = start + "[Set aside old approval]".chars().count() as u16 - 3;
    click(&mut app, (x, y));
    let grid = screen(&app);
    let (confirm, row) = place(&grid, "[Set aside]");
    assert_eq!(row, y, "{}", grid.text());
    assert!((confirm..confirm + 11).contains(&x), "{}", grid.text());
    click(&mut app, (x, y));
    assert!(
        crate::harness_revisions::refusal(&root).is_some(),
        "set aside by a double click"
    );
    let text = screen(&app)
        .text()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains("it takes a press of its own"), "{text}");
    assert!(
        text.contains("Set aside the old approval for invoice-import?"),
        "{text}"
    );
    // A press of its own, later, does.
    app.view.last_click = None;
    click(&mut app, (x, y));
    assert!(crate::harness_revisions::refusal(&root).is_none());
    crate::harness_revisions::as_before_a_restart();
}

/// Set aside, pressed before the question has stood there `DIALOG_ARM`, isn't taken, as other
/// answers that lose something aren't; pressed after, it is.
#[cfg(unix)]
#[test]
fn set_aside_waits_until_its_question_has_stood() {
    let (_home, _dir, root, mut app) = refused_review();
    app.arm_dialogs();
    let clock = app.stop_clock();
    press(&mut app, "[Set aside old approval]");
    app.view.last_click = None;
    press(&mut app, "[Set aside]");
    assert!(
        crate::harness_revisions::refusal(&root).is_some(),
        "set aside too soon"
    );
    clock.advance(crate::app::DIALOG_ARM);
    app.view.last_click = None;
    press(&mut app, "[Set aside]");
    assert!(crate::harness_revisions::refusal(&root).is_none());
    crate::harness_revisions::as_before_a_restart();
}

/// Enter in the box for why, which answers Manage's questions, never sets an approval aside,
/// wherever the keyboard was left.
#[cfg(unix)]
#[test]
fn enter_in_the_box_for_why_never_sets_an_approval_aside() {
    let (_home, _dir, root, mut app) = refused_review();
    press(&mut app, "[Set aside old approval]");
    app.setup_page.as_mut().unwrap().focus = Some(Hit::Field(crate::setup_page::Field::Reason));
    key(&mut app, Key::Enter);
    assert!(
        crate::harness_revisions::refusal(&root).is_some(),
        "set aside by Enter in the box"
    );
    crate::harness_revisions::as_before_a_restart();
}

/// Only the words and choices travel. A client draws the step and edits
/// its own boxes without access to the project or the server's Page.
#[test]
fn setup_answers_draw_and_edit_independently_after_a_trip_over_the_wire() {
    use cellix_components::setup_page::{Form, Look, lay};
    use cellix_wire::setup::Shown;
    let _home = Home::new();
    let (_dir, root) = project();
    let mut app = App::new(root, (150, 60));
    app.run(Command::SetupProjectHarness);
    let shown = app.setup_page.as_ref().unwrap().shown();
    let bytes = cellix_wire::encode(&shown).unwrap();
    let copy: Shown = cellix_wire::decode(&bytes).unwrap();
    assert_eq!(copy, shown);
    let mut first = Form::new(&copy);
    let mut second = Form::new(&copy);
    first.objective.insert("Read the invoices");
    second.objective.insert("Check the totals");
    for (form, own, other) in [
        (first, "Read the invoices", "Check the totals"),
        (second, "Check the totals", "Read the invoices"),
    ] {
        let theme = &app.view.theme;
        let look = Look {
            hover: None,
            theme,
            measure: &cellix_render::CellMeasure,
        };
        let mut grid = Grid::new(80, 44, theme.text);
        let laid = lay(
            Some(&mut grid),
            cellix_render::Rect::new(0, 0, 80, 44),
            &form.page(&copy),
            &look,
        );
        let text = grid.text();
        assert!(text.contains(own) && !text.contains(other), "{text}");
        let (x, y) = place(&grid, "Next");
        assert_eq!(laid.at(x, y), Some(Hit::Next));
    }
    assert!(app.setup_page.as_ref().unwrap().objective.text().is_empty());
}

#[test]
fn the_scan_owns_the_offered_proposal_even_after_another_window_takes_focus() {
    let (_dir, root) = project();
    let proposal = harness::preview(
        "Check the calibration",
        &["engineering"],
        &["A passing check"],
        None,
    )
    .unwrap();
    let path = root.join("proposal.json");
    fs::write(&path, serde_json::to_vec(&proposal).unwrap()).unwrap();
    let mut app = App::new(root.clone(), (140, 46));
    app.open_setup_page(false);
    typed(&mut app, "Frame draft");
    let scanning = app.add_view_sized((120, 45));
    let other = app.add_view_sized((100, 40));
    for id in [scanning, other] {
        app.with_view(id, |app| {
            app.view.draws_setup = true;
            let mut page = crate::setup_page::Page::new(&root, id == scanning);
            if id == scanning {
                page.scanning = Some(7);
            } else {
                page.objective.set("Other draft");
            }
            app.view.state_setup = Some(page);
        });
    }
    app.views.programs_by = Some(other);
    let said = app.offer_harness(&path);
    assert!(said.contains("Opened the proposal"), "{said}");
    assert!(screen(&app).text().contains("Frame draft"));
    app.with_view(scanning, |app| {
        let shown = app.state_setup().unwrap();
        assert_eq!(shown.origin, cellix_wire::setup::Origin::Offered);
        assert_eq!(shown.objective, "Check the calibration");
        assert!(!shown.scanning);
    });
    let refused = app.offer_harness(&path);
    assert!(refused.starts_with("error:"), "{refused}");
    app.with_view(other, |app| {
        assert_eq!(app.state_setup().unwrap().objective, "Other draft")
    });
}
