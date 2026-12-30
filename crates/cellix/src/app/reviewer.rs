//! The reviewer: an agent started on the changes Review shows, told to read them and leave
//! what it finds as suggested comments, which Review shows under their lines to keep or
//! dismiss. It starts from Review's "Review with…", from the palette, or as the Reviewer
//! role on the side pane's +.

use super::*;

use crate::review::Suggested;
use crate::roles;

/// What the reviewer is called among the agents here, while the name is free.
const REVIEWER: &str = "reviewer";
/// The row that ends Review with…, for agents that aren't set up here.
pub(super) const SET_UP_AGENTS: &str = "Set up more agents…";

impl App {
    /// The menu Review with… drops at `at`: every agent installed here, each with its own mark,
    /// and after a rule, Set up more agents…, which opens Settings at Integrations. A list shows
    /// what a press acts on: four of its six rows were agents not installed, dimmed, that did
    /// nothing (0.11.0's review of `next`, 175). From the button, it stands 8 px under it.
    pub(super) fn show_review_with_menu(&mut self, (at, button): ((u16, u16), bool)) {
        let agents = self.available_agents();
        let theme = &self.view.theme;
        let mut items: Vec<MenuItem> = agents
            .iter()
            .map(|offered| {
                let (icon, color) = crate::agents::mark(&offered.like, theme);
                MenuItem::new(
                    offered.name.clone(),
                    MenuAction::ReviewWith(offered.program.clone()),
                )
                .icon(icon, color)
            })
            .collect();
        let more = MenuItem::new(SET_UP_AGENTS, MenuAction::SetUpAgents)
            .icon(Icon::Settings, theme.activity.fg);
        items.push(if items.is_empty() {
            more
        } else {
            more.after_rule()
        });
        let screen = Rect::new(0, 0, self.view.size.0.saturating_sub(1), self.view.size.1);
        let mut menu = Menu::new(at, items, &*self.view.measure, screen);
        // Under the button, which all but fills its row, it hangs 8 px clear of its foot, as a
        // menu under a line does (`Menu::hang`): it stood 3 px under the button's foot, and
        // then, hung as from a line at the row's top, 15.
        if let Some((_, row)) = self.view.measure.cell_pixels().filter(|_| button) {
            let row = row as f32;
            let line = row / self.view.measure.row_air().max(1.0);
            let clear = cellix_render::air_under_button(row, line);
            menu.hang_under(&*self.view.measure, screen, clear);
        }
        self.view.overlay = Overlay::Menu(menu);
    }

    /// Review with… from the palette: Review opens on the changes, and the menu drops from
    /// its button, or from the top of Review where it has no list.
    pub(super) fn review_with_menu(&mut self) {
        if self.review.is_none() {
            self.show_review(self.new_review(self.workspace.root().to_path_buf()));
        }
        let area = self.main_area();
        let at = self.review.as_ref().and_then(|r| r.review_with_at(area));
        let from = at.unwrap_or((area.x + 2, area.y + 1));
        self.show_review_with_menu((from, at.is_some()));
    }

    /// Starts `program` reviewing the changes Review compares, or those since the last
    /// commit with Review closed: the Reviewer role's prompt, its first line saying which
    /// changes, as the agent called reviewer. The agent picked is kept for the one-press pass
    /// before a commit or a push.
    pub(super) fn review_with(&mut self, program: &str) {
        let range = self.review.as_ref().map(|review| review.agent_range());
        self.review_range_with(program, range.as_deref());
    }

    #[cfg(test)]
    pub(crate) fn review_test_agents(&mut self, disabled: &[&str]) {
        self.agents.pretend_installed(&["codex", "gemini"]);
        self.settings.disabled_agents = disabled.iter().map(|s| s.to_string()).collect();
    }

    pub(crate) fn available_agents(&mut self) -> Vec<crate::agents::Offered> {
        self.agents.look_for_agents(
            &self.settings.agents,
            &self.settings.disabled_agents,
            &self.side_path(),
        );
        self.agents
            .installed_agents()
            .iter()
            .filter(|o| o.program != crate::agents::SHELL.1)
            .cloned()
            .collect()
    }

    pub(crate) fn state_set_up_agents(&mut self) {
        self.as_let_through(|app| app.menu_action(MenuAction::SetUpAgents));
    }

    pub(crate) fn review_range_with(&mut self, program: &str, range: Option<&str>) {
        if self.start_reviewer(program, range) {
            let name = self.agent_called(program);
            self.say(format!(
                "{name} is reviewing: what it finds shows in Review, to keep or dismiss"
            ));
        }
        if self.settings.review_agent.as_deref() != Some(program) {
            self.settings.review_agent = Some(program.to_string());
            let _ = self.store_setting("review_agent", program.into());
        }
    }

    /// The Reviewer role's prompt with `range` as its first line, started in `program` as the
    /// agent called reviewer. Says whether there was a Reviewer to start.
    fn start_reviewer(&mut self, program: &str, range: Option<&str>) -> bool {
        let roles = roles::find(self.workspace.root(), self.personal_roles().as_deref());
        let Some(role) = roles.iter().find(|r| r.name.eq_ignore_ascii_case(REVIEWER)) else {
            return false;
        };
        let prompt = with_range(&role.prompt, range);
        self.team.wanted.replace(Some(REVIEWER.to_string()));
        self.start_role(program, &prompt);
        self.team.wanted.replace(None);
        true
    }

    /// What an installed agent is called, by its program.
    fn agent_called(&self, program: &str) -> String {
        self.agents
            .installed_agents()
            .iter()
            .find(|o| o.program == program)
            .map_or_else(
                || crate::agents::display_name(program).to_string(),
                |o| o.name.clone(),
            )
    }

    /// One press before a commit or a push: the reviewer reads what that would take, and what
    /// it finds lands as suggested comments, in Review and in Comments. It reads what's staged
    /// where anything is, else every change since the last commit, else the commits not pushed
    /// yet. The agent is the one last picked in Review with…, else the first installed; with
    /// none installed, Review with…'s menu says how to set one up.
    pub(super) fn review_pass(&mut self) {
        let root = self.workspace.root().to_path_buf();
        let Some((range, what)) = pass_range(&root) else {
            self.say("Nothing to review: no changes, and nothing to push");
            return;
        };
        self.agents.look_for_agents(
            &self.settings.agents,
            &self.settings.disabled_agents,
            &self.side_path(),
        );
        let installed: Vec<String> = self
            .agents
            .installed_agents()
            .iter()
            .filter(|o| o.program != crate::agents::SHELL.1)
            .map(|o| o.program.clone())
            .collect();
        let remembered = self.settings.review_agent.clone();
        let program = remembered
            .filter(|p| installed.contains(p))
            .or_else(|| installed.first().cloned());
        let Some(program) = program else {
            self.review_with_menu();
            return;
        };
        if self.start_reviewer(&program, Some(&range)) {
            let name = self.agent_called(&program);
            self.say(format!(
                "{name} is reviewing {what}: what it finds shows in Review and Comments"
            ));
        }
    }

    /// Opens what a waiting turn changed, by its place in Review's queue, and takes it out of
    /// the queue: it's been looked at.
    pub(super) fn open_waiting(&mut self, index: usize) {
        let Some(turn) = self
            .review
            .as_ref()
            .and_then(|r| r.waiting.get(index).cloned())
        else {
            return;
        };
        let root = self.workspace.root().to_path_buf();
        mark_reviewed(&root, &turn.commit);
        let shown = self
            .review
            .as_mut()
            .and_then(|r| r.show_waiting_turn(&turn));
        if shown.is_none() {
            self.say("That turn's checkpoint is gone");
        }
    }

    /// Opens what an agent attached as proof, by its place in Review's list: a screenshot
    /// as a picture, a test's output as text.
    pub(super) fn open_evidence(&mut self, index: usize) {
        let Some(proof) = self
            .review
            .as_ref()
            .and_then(|r| r.evidence.get(index).cloned())
        else {
            return;
        };
        let path = self.workspace.root().join(&proof.file);
        if !path.is_file() {
            self.say(format!("{} is gone", proof.file.display()));
        } else if let Err(e) = self.open(&path) {
            self.say(format!("Could not open {}: {e}", proof.file.display()));
        }
    }

    /// Review on the oldest turn that waits for the person, from the palette or the +'s offer.
    pub(super) fn review_waiting(&mut self) {
        if self.review.is_none() {
            self.show_review(self.new_review(self.workspace.root().to_path_buf()));
        }
        if let Some(review) = self.review.as_mut() {
            review.refresh();
        }
        if self.review.as_ref().is_some_and(|r| r.waiting.is_empty()) {
            self.say("No agent turn waits for your review");
            return;
        }
        self.open_waiting(0);
    }

    /// How many agent turns here wait for the person's review, read now.
    pub(super) fn waiting_count(&self) -> usize {
        let root = self.workspace.root();
        let events = cellix_review::tasks::load(root);
        let head = cellix_review::tasks::head_time(root);
        cellix_review::tasks::waiting(root, &events, head).len()
    }

    /// What agents have suggested that nobody has kept or dismissed yet, for Review.
    pub(super) fn suggestions(&self) -> Vec<Suggested> {
        let open = self.threads.iter();
        open.filter(|t| !t.resolved && !t.suggested_by.is_empty())
            .map(|t| Suggested {
                id: t.id,
                file: t.file.clone(),
                line: t.line,
                by: t.suggested_by.clone(),
                kind: t.kind.clone(),
                text: t.text.clone(),
            })
            .collect()
    }

    /// An agent's suggestion kept: it's the person's comment now, and goes to the agent as
    /// theirs do: one on code with the review, one on a document as a thread no agent has had.
    /// A kept one on a document was left as told, so it never went.
    pub(super) fn keep_suggestion(&mut self, id: u32) {
        self.undoable("Suggestion kept", &[id], |app| app.keep_suggestion_now(id));
    }

    fn keep_suggestion_now(&mut self, id: u32) {
        let named = self.threads.iter().find(|t| t.id == id);
        let on_plan = named.is_some_and(|t| self.is_waiting_plan(&t.file));
        let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) else {
            return;
        };
        thread.suggested_by.clear();
        // In a run for another program nothing would read it among the review's comments, so it
        // waits as a thread, which is kept with the rest (#309).
        let code = Dialect::of(Path::new(&thread.file)).is_none() && !self.for_another;
        if !code {
            thread.told = None;
        }
        // On the plan that waits it's for its answer, as any comment there is.
        if on_plan {
            thread.for_plan = true;
            thread.told = Some(thread.replies.len());
        }
        let comment = Comment {
            file: thread.file.clone(),
            line: thread.line,
            text: thread.text.clone(),
            quote: thread.quote.clone(),
            removed: false,
            thread: Some(id),
        };
        if on_plan {
            let file = self.comment_file(Path::new(&comment.file));
            if let Some(plan) = &mut self.plan {
                plan.notes.retain(|note| note.thread != Some(id));
                plan.notes.push(Comment { file, ..comment });
            }
        } else if code {
            self.put_note(comment);
        }
        self.save_threads();
    }

    pub(super) fn dismiss_suggestion(&mut self, id: u32) {
        self.undoable("Suggestion dismissed", &[id], |app| {
            if let Some(thread) = app.threads.iter_mut().find(|t| t.id == id) {
                thread.resolved = true;
            }
            app.save_threads();
        });
    }
}

/// Logs that the person read one turn's changes, by the checkpoint it began at, which takes
/// it out of what waits for their review.
pub(super) fn mark_reviewed(root: &Path, commit: &str) {
    let event = cellix_review::tasks::Event::Reviewed {
        at: cellix_review::tasks::now(),
        commit: commit.to_string(),
    };
    let _ = cellix_review::tasks::record(root, &event);
}

/// What a pass before a commit or a push reads, as the reviewer's first line and as said
/// on the bar: what's staged, else every change since the last commit, else the commits not
/// pushed yet. None with nothing to commit or push.
pub(super) fn pass_range(root: &Path) -> Option<(String, &'static str)> {
    if cellix_review::staged_count(root) > 0 {
        return Some((
            "Review the changes staged for the next commit in this folder: see them with `git diff --cached`.".to_string(),
            "the staged changes",
        ));
    }
    if !cellix_review::changed_files(root).is_empty() {
        return Some((
            "Review the changes in this folder since the last commit: see them with `git diff HEAD`, and `git status` for files that are new.".to_string(),
            "the changes since the last commit",
        ));
    }
    let ahead = cellix_review::ahead_behind(root).is_some_and(|(ahead, _)| ahead > 0);
    ahead.then(|| {
        (
            "Review the commits not pushed yet in this folder: see them with `git diff @{upstream}...HEAD`, and `git log @{upstream}..HEAD` for what each says.".to_string(),
            "the commits not pushed yet",
        )
    })
}

/// The reviewer's prompt with its first line saying which changes: `range` in place of the
/// line that names them, or before the rest where a project's own Reviewer has none.
fn with_range(prompt: &str, range: Option<&str>) -> String {
    let Some(range) = range else {
        return prompt.to_string();
    };
    match prompt.split_once('\n') {
        Some((first, rest)) if first.starts_with("Review the changes") => {
            format!("{range}\n{rest}")
        }
        _ if prompt.starts_with("Review the changes") => range.to_string(),
        _ => format!("{range}\n\n{prompt}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::Review;
    use cellix_input::{Mods, MouseEvent};
    use std::fs;

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap()
            .status;
        assert!(status.success(), "git {args:?}");
    }

    fn screen(app: &App) -> Grid {
        let mut grid = Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    fn press(app: &mut App, (x, y): (u16, u16)) {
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

    /// Where `words` start on screen, a column into them.
    fn place_of(grid: &Grid, words: &str) -> (u16, u16) {
        (0..grid.height())
            .find_map(|y| {
                let row = grid.row_text(y);
                let at = row.find(words)?;
                Some((row[..at].chars().count() as u16 + 1, y))
            })
            .unwrap_or_else(|| panic!("no {words}: {}", grid.text()))
    }

    /// A committed project with a line added to review, and an app that counts Codex and
    /// Gemini CLI as installed, whatever this machine has, with a stand-in for them that
    /// writes down what it was started with, in a folder of its own. Claude Code isn't, so
    /// it's never started here: starting it writes its plugin into the real home folder.
    fn project() -> (tempfile::TempDir, tempfile::TempDir, App, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("queue.txt"), "one\ntwo\n").unwrap();
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["config", "user.email", "t@example.com"]);
        git(dir.path(), &["config", "user.name", "Tester"]);
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "base"]);
        fs::write(dir.path().join("queue.txt"), "one\ntwo\nthree\n").unwrap();
        let aside = tempfile::tempdir().unwrap();
        let heard = aside.path().join("heard.txt");
        let fake = aside.path().join("stand-in");
        // Written aside and moved into place, so the test never reads it half written: a
        // long prompt goes out in more than one write, and on a loaded machine the test can
        // look between them.
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' started \"$@\" > '{0}.part'\nmv '{0}.part' '{0}'\nsleep 9\n",
            heard.display()
        );
        crate::test_program::write_program(&fake, script).unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.agents.pretend_installed(&["codex", "gemini"]);
        app.agent_program = Some(fake.display().to_string());
        (dir, aside, app, heard)
    }

    /// What the stand-in was started with, once it has said.
    fn heard(app: &mut App, file: &Path) -> String {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            app.poll();
            if let Ok(text) = fs::read_to_string(file)
                && text.ends_with('\n')
            {
                return text;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the stand-in never ran"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn settle(app: &mut App) {
        while app.review.as_ref().is_some_and(Review::is_reading) {
            app.poll();
        }
    }

    /// The row of Review's cards with a suggestion on it, its Keep and Dismiss with it: the
    /// Comments list beside says who suggested it on a row of its own.
    fn suggestion_row(grid: &Grid) -> u16 {
        (0..grid.height())
            .find(|y| {
                let row = grid.row_text(*y);
                row.find("Suggested by")
                    .is_some_and(|at| row.find("Dismiss").is_some_and(|dismiss| dismiss > at))
            })
            .unwrap_or_else(|| panic!("no suggestion in Review:\n{}", grid.text()))
    }

    fn suggest(app: &mut App, line: usize, text: &str) -> u32 {
        let (made, number) = std::sync::mpsc::channel();
        app.serve(Request::Suggest {
            file: "queue.txt".into(),
            line,
            kind: "Correctness".into(),
            quote: "three".into(),
            text: text.into(),
            author: "Codex".into(),
            made,
        });
        number.recv().unwrap()
    }

    /// Review with… lists what a press on it starts, the agents installed here, and ends
    /// with Set up more agents…, which opens Settings at Integrations: four of its six rows
    /// were agents not installed, dimmed, that did nothing (0.11.0's review of `next`, 175).
    #[cfg(unix)]
    #[test]
    fn review_with_lists_what_it_starts_and_sets_up_more() {
        let (dir, _aside, mut app, _file) = project();
        app.show_review(app.new_review(dir.path().to_path_buf()));
        settle(&mut app);
        let at = place_of(&screen(&app), "Review with");
        press(&mut app, at);
        let Overlay::Menu(menu) = &app.view.overlay else {
            panic!("a menu drops");
        };
        let labels: Vec<String> = menu.labels();
        assert_eq!(labels, ["Codex", "Gemini CLI", SET_UP_AGENTS], "{labels:?}");
        let text = screen(&app).text();
        assert!(!text.contains("not installed"), "{text}");
        // The last row opens Settings at Integrations.
        let at = place_of(&screen(&app), "Set up more");
        press(&mut app, at);
        let page = app.settings_page.as_ref().expect("Settings opens");
        assert_eq!(page.section, crate::settings_page::Section::Integrations);
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_reviews_the_changes_and_what_it_finds_shows_in_review() {
        let (dir, _aside, mut app, file) = project();
        app.show_review(app.new_review(dir.path().to_path_buf()));
        settle(&mut app);

        // Review's list has Review with…, which drops a menu of the agents.
        let at = place_of(&screen(&app), "Review with");
        press(&mut app, at);
        assert!(matches!(app.view.overlay, Overlay::Menu(_)), "a menu drops");
        let text = screen(&app).text();
        assert!(text.contains("Gemini CLI"), "{text}");
        assert!(
            !text.contains("not installed"),
            "Claude Code isn't, and isn't listed: {text}"
        );

        // Codex starts as the reviewer, told the Reviewer role's prompt as it starts: which
        // changes and how to see them, that it's read-only, and how to leave what it finds.
        let at = place_of(&screen(&app), "Codex");
        press(&mut app, at);
        assert_eq!(app.dock.sessions.len(), 1);
        assert_eq!(app.dock.sessions[0].called(), Some("reviewer"));
        let said = heard(&mut app, &file);
        assert!(said.starts_with("started\n"), "{said}");
        assert!(said.contains("since the last commit"), "{said}");
        assert!(said.contains("`git diff HEAD`"), "{said}");
        assert!(said.contains("read-only"), "{said}");
        assert!(
            said.contains("cellix suggest <file> <line> <kind>"),
            "{said}"
        );

        // What it suggests shows in Review under its line: who, what kind, what, and Keep
        // and Dismiss.
        let kept = suggest(&mut app, 3, "Past the limit.");
        let grid = screen(&app);
        let row = suggestion_row(&grid);
        let line = grid.row_text(row);
        assert!(line.contains("Suggested by Codex · Correctness"), "{line}");
        assert!(line.contains("Past the limit."), "{line}");
        assert!(line.contains("Keep") && line.contains("Dismiss"), "{line}");
        let (_, three) = place_of(&grid, "three");
        assert!(three < row, "under its line:\n{}", grid.text());

        // Kept, it's the person's comment, which goes with the review.
        let x = line.find("Keep").unwrap();
        press(&mut app, (line[..x].chars().count() as u16 + 1, row));
        let thread = app.threads.iter().find(|t| t.id == kept).unwrap();
        assert!(thread.suggested_by.is_empty(), "the person's own now");
        let comments = app.comments.lock().unwrap().clone();
        assert!(
            comments
                .iter()
                .any(|c| c.file == "queue.txt" && c.line == 3 && c.text == "Past the limit."),
            "{comments:?}"
        );
        let text = screen(&app).text();
        assert!(!text.contains("Suggested by Codex"), "{text}");
        assert!(text.contains("Your comment"), "{text}");

        // Dismissed, it's gone.
        let dropped = suggest(&mut app, 3, "Name it.");
        let grid = screen(&app);
        let row = suggestion_row(&grid);
        let line = grid.row_text(row);
        let x = line.find("Dismiss").unwrap();
        press(&mut app, (line[..x].chars().count() as u16 + 1, row));
        let thread = app.threads.iter().find(|t| t.id == dropped).unwrap();
        assert!(thread.resolved);
        assert!(!screen(&app).text().contains("Name it."));
    }

    /// Review beside Commit is one press: the reviewer reads what's staged, else what changed
    /// since the last commit, in the agent last picked in Review with…, else the first
    /// installed, and what it finds lands as suggestions.
    #[cfg(unix)]
    #[test]
    fn one_press_beside_commit_reviews_what_is_staged() {
        let (dir, _aside, mut app, file) = project();
        // The agent picked last in Review with… is the one the pass uses.
        app.settings.review_agent = Some("gemini".to_string());
        git(dir.path(), &["add", "queue.txt"]);
        app.run(Command::ShowSourceControl);
        // On Commit's row, after it, once the panel has read git.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (x, y) = loop {
            app.poll();
            let grid = screen(&app);
            let found = (0..grid.height()).find_map(|y| {
                let row = grid.row_text(y);
                let commit = row.find("Commit")?;
                let at = commit + row[commit..].find("Review")?;
                Some((row[..at].chars().count() as u16 + 1, y))
            });
            if let Some(found) = found {
                break found;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Review stands beside Commit:\n{}",
                grid.text()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        press(&mut app, (x, y));
        assert_eq!(app.dock.sessions.len(), 1, "one press starts it");
        assert_eq!(app.dock.sessions[0].called(), Some("reviewer"));
        let said = heard(&mut app, &file);
        assert!(said.contains("staged for the next commit"), "{said}");
        assert!(said.contains("`git diff --cached`"), "{said}");
        assert!(said.contains("cellix suggest"), "{said}");
        let told = app
            .route
            .window(|w| w.said.clone().unwrap_or_default())
            .unwrap_or_else(|| app.message.borrow().clone());
        assert!(
            told.contains("Gemini CLI is reviewing the staged changes"),
            "{told}"
        );
        // What it finds lands as a suggestion, as any reviewer's does.
        suggest(&mut app, 3, "Bound the queue.");
        assert!(app.threads.iter().any(|t| t.suggested_by == "Codex"));

        // With nothing staged, it reads every change since the last commit.
        git(dir.path(), &["reset", "-q"]);
        assert_eq!(
            pass_range(dir.path()).map(|(_, what)| what),
            Some("the changes since the last commit")
        );
        git(dir.path(), &["commit", "-qam", "done"]);
        assert_eq!(pass_range(dir.path()), None, "no remote: nothing to push");
    }

    /// The turns that wait for review are one list at the head of Review's, oldest first, each
    /// with its agent, what it was asked and how many files it changed. A press opens what that
    /// turn changed and takes it out of the list; the + offers to review them first while three
    /// or more wait, and the palette opens the oldest.
    #[test]
    fn turns_waiting_for_review_are_listed_oldest_first_and_open_their_changes() {
        let (dir, _aside, mut app, _) = project();
        let root = dir.path();
        let prompt = |at: u64, agent: &str, text: &str| {
            let turn = cellix_review::checkpoint(root, text).unwrap();
            let event = cellix_review::tasks::Event::Prompt {
                at,
                session: agent.into(),
                agent: agent.into(),
                text: text.into(),
                commit: Some(turn.commit),
                threads: 0,
                attempt: None,
            };
            cellix_review::tasks::record(root, &event).unwrap();
        };
        let now = cellix_review::tasks::now();
        prompt(now, "Claude Code", "Refunds");
        fs::write(
            root.join("refund.rs"),
            "fn refund() {}
",
        )
        .unwrap();
        prompt(now + 1, "Codex", "Bound");
        fs::write(
            root.join("bound.rs"),
            "fn bound() {}
",
        )
        .unwrap();
        prompt(now + 2, "Gemini CLI", "Limit");
        fs::write(
            root.join("limit.rs"),
            "fn limit() {}
",
        )
        .unwrap();

        app.show_review(app.new_review(root.to_path_buf()));
        settle(&mut app);
        let grid = screen(&app);
        let (_, heading) = place_of(&grid, "TO REVIEW");
        let (_, first) = place_of(&grid, "Refunds · Claude");
        let (_, second) = place_of(&grid, "Bound · Codex");
        assert!(heading < first && first < second, "{}", grid.text());
        assert!(
            grid.row_text(heading).contains('3'),
            "{}",
            grid.row_text(heading)
        );
        assert!(grid.row_text(first).contains("1 file"));

        // Three wait, so the + offers to review them before starting more.
        app.show_start_menu((10, 2));
        let Overlay::Menu(menu) = &app.view.overlay else {
            panic!("the + drops its menu");
        };
        assert_eq!(menu.labels()[0], "Review 3 Waiting Turns First");
        app.view.overlay = Overlay::None;

        // A press opens what that turn changed, and it leaves the list.
        let at = place_of(&screen(&app), "Refunds · Claude");
        press(&mut app, at);
        let text = screen(&app).text();
        assert!(text.contains("refund.rs"), "{text}");
        assert!(
            !text.contains("limit.rs"),
            "only that turn's changes:
{text}"
        );
        assert!(!text.contains("Refunds · Claude"), "{text}");
        assert!(text.contains("Bound · Codex"), "{text}");

        // The palette goes to the oldest still waiting.
        app.run(Command::ReviewWaiting);
        let text = screen(&app).text();
        assert!(
            text.contains("bound.rs") && !text.contains("refund.rs"),
            "{text}"
        );
        assert_eq!(app.waiting_count(), 1);
    }

    /// Where more than one agent changed things since the last commit, Review's list is one
    /// review grouped by agent: first the files more than one changed, to read together, then
    /// each agent's own, then what no agent's turn changed. A shared file says so over its cards.
    #[test]
    fn changes_from_several_agents_are_grouped_by_agent_with_shared_files_first() {
        let (dir, _aside, mut app, _) = project();
        let root = dir.path();
        let prompt = |at: u64, agent: &str| {
            let turn = cellix_review::checkpoint(root, agent).unwrap();
            let event = cellix_review::tasks::Event::Prompt {
                at,
                session: agent.into(),
                agent: agent.into(),
                text: "work".into(),
                commit: Some(turn.commit),
                threads: 0,
                attempt: None,
            };
            cellix_review::tasks::record(root, &event).unwrap();
        };
        let now = cellix_review::tasks::now();
        prompt(now, "Claude Code");
        fs::write(root.join("orders.rs"), "fn order() {}\n").unwrap();
        fs::write(root.join("shared.rs"), "fn one() {}\n").unwrap();
        prompt(now + 1, "Codex");
        fs::write(root.join("shared.rs"), "fn one() {}\nfn two() {}\n").unwrap();
        fs::write(root.join("limits.rs"), "fn limit() {}\n").unwrap();

        app.show_review(app.new_review(root.to_path_buf()));
        settle(&mut app);
        let grid = screen(&app);
        // The groups are sub-headings under CHANGES, a column in from the files; the shared one
        // has its dot first.
        let (_, changes) = place_of(&grid, "CHANGES");
        let (words, shared) = place_of(&grid, "More than one agent");
        assert!(changes < shared, "{}", grid.text());
        let column = usize::from(words - 1) - 3;
        let at = |from: usize, name: &str| {
            (0..grid.height())
                .find(|y| {
                    let text: String = grid.row_text(*y).chars().skip(from).collect();
                    text.starts_with(name)
                })
                .unwrap_or_else(|| panic!("no {name}:\n{}", grid.text()))
        };
        let claude = at(column + 1, "Claude Code");
        let codex = at(column + 1, "Codex");
        let other = at(column + 1, "Not in an agent");
        assert!(
            shared < claude && claude < codex && codex < other,
            "{}",
            grid.text()
        );
        // A row of air over each label after the first: the label heads its files.
        let above: String = grid.row_text(codex - 1).chars().take(36).collect();
        assert!(!above.contains(".rs"), "{}", grid.text());
        // The files, in the list's column.
        let file = |name: &str| at(column, name);
        assert!(shared < file("shared.rs") && file("shared.rs") < claude);
        assert!(claude < file("orders.rs") && file("orders.rs") < codex);
        assert!(codex < file("limits.rs") && file("limits.rs") < other);
        // queue.txt was changed before any agent's turn.
        assert!(other < file("queue.txt"), "{}", grid.text());

        // Open, the shared file names both over its cards.
        press(&mut app, (column as u16 + 1, file("shared.rs")));
        let text = screen(&app).text();
        assert!(
            text.contains("Claude Code and Codex both changed this file"),
            "{text}"
        );
        // One agent's own file says nothing of the sort.
        press(&mut app, (column as u16 + 1, file("orders.rs")));
        assert!(!screen(&app).text().contains("both changed this file"));
    }

    /// With one agent or none, Review's list keeps the files in Source Control's order, not
    /// riskiest first, and a row of air stands between its header line and the first file.
    #[test]
    fn review_lists_files_in_source_controls_order_with_air_under_its_header() {
        let (dir, _aside, mut app, _) = project();
        let root = dir.path();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("docs/guide.md"), "guide\n").unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        app.show_review(app.new_review(root.to_path_buf()));
        settle(&mut app);
        let grid = screen(&app);
        let in_list = |y: u16| -> String { grid.row_text(y).chars().take(36).collect() };
        let row = |name: &str| {
            (0..grid.height())
                .find(|y| in_list(*y).contains(name) && !in_list(*y).contains("CHANGES"))
                .unwrap_or_else(|| panic!("no {name}:\n{}", grid.text()))
        };
        // Source Control's order: tracked changes, then new files, each by path. Ranking by
        // risk would put src/main.rs before docs/guide.md.
        let (queue, guide, main) = (row("queue.txt"), row("docs/guide.md"), row("src/main.rs"));
        assert!(queue < guide && guide < main, "{}", grid.text());
        // A row of air under the header: the first file is two rows below it.
        let header = (0..grid.height())
            .find(|y| in_list(*y).contains("CHANGES"))
            .unwrap();
        assert_eq!(queue, header + 2, "{}", grid.text());
    }

    /// What an agent attached as proof of a turn stands in Review's list beside that turn's
    /// changes, with who attached it, and a press opens it; another turn's proof isn't there.
    #[test]
    fn evidence_stands_beside_the_turn_it_proves_and_opens() {
        let (dir, _aside, mut app, _) = project();
        let root = dir.path();
        let prompt = |at: u64, text: &str| {
            let turn = cellix_review::checkpoint(root, text).unwrap();
            let event = cellix_review::tasks::Event::Prompt {
                at,
                session: "s".into(),
                agent: "Codex".into(),
                text: text.into(),
                commit: Some(turn.commit),
                threads: 0,
                attempt: None,
            };
            cellix_review::tasks::record(root, &event).unwrap();
        };
        let now = cellix_review::tasks::now();
        prompt(now, "Refunds");
        fs::write(root.join("refund.rs"), "fn refund() {}\n").unwrap();
        let output = root.join("tests.txt");
        fs::write(&output, "test refund ... ok\n").unwrap();
        cellix_review::tasks::attach_evidence(root, &output, "Codex", "Refund tests pass").unwrap();
        fs::remove_file(&output).unwrap();
        prompt(cellix_review::tasks::now() + 100, "Bound");
        fs::write(root.join("bound.rs"), "fn bound() {}\n").unwrap();

        app.show_review(app.new_review(root.to_path_buf()));
        settle(&mut app);
        // Since the last commit, every turn's proof.
        let grid = screen(&app);
        let (_, heading) = place_of(&grid, "EVIDENCE");
        let (_, row) = place_of(&grid, "Refund tests pass");
        assert_eq!(row, heading + 1);
        assert!(
            grid.row_text(row).contains("Codex"),
            "{}",
            grid.row_text(row)
        );

        // The second turn's own changes have none of the first's proof.
        let at = place_of(&grid, "Bound · Codex");
        press(&mut app, at);
        assert!(!screen(&app).text().contains("Refund tests pass"));
        let at = place_of(&screen(&app), "Refunds · Codex");
        press(&mut app, at);
        let grid = screen(&app);
        let at = place_of(&grid, "Refund tests pass");
        press(&mut app, at);
        let opened = app.editors[app.active()]
            .buffer
            .path()
            .map(Path::to_path_buf);
        let opened = opened.expect("the proof opens in a tab");
        assert!(
            opened.starts_with(root.join(".cellix/evidence")),
            "{opened:?}"
        );
        assert_eq!(fs::read_to_string(&opened).unwrap(), "test refund ... ok\n");
    }

    /// From the palette, with Review closed: it opens on the changes and the menu drops
    /// from its button.
    #[test]
    fn the_palette_reviews_with_an_agent_from_review() {
        let (_dir, _aside, mut app, _) = project();
        app.run(Command::ReviewWith);
        assert!(app.review.is_some());
        assert!(matches!(app.view.overlay, Overlay::Menu(_)), "a menu drops");
    }

    /// A turn's changes are named by its checkpoints, in place of the last commit.
    #[test]
    fn the_reviewer_is_told_which_changes() {
        let role = "Review the changes since the last commit: `git diff HEAD`.\n\nRead-only.";
        let turn = "Review the changes one agent turn made: `git diff a b`.";
        assert_eq!(
            with_range(role, Some(turn)),
            format!("{turn}\n\nRead-only.")
        );
        assert_eq!(with_range(role, None), role);
        // A project's own Reviewer that doesn't say is told before the rest.
        assert_eq!(
            with_range("Be brief.", Some(turn)),
            format!("{turn}\n\nBe brief.")
        );
    }
}
