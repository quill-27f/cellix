//! Roles in the Agents tab: a press starts one as the + menu does, a right-click edits or
//! deletes it, and New Role… writes one from a template. A built-in role is the binary's own,
//! so editing one first copies it where the person picks. Kept apart from `app.rs`, which
//! reaches here through a handful of calls.

use super::*;

use crate::agents::AGENTS;
use crate::roles::{self, Source};

/// What a new role's file is called, before a number where that's taken.
const NEW_ROLE_FILE: &str = "new-role";

impl App {
    /// The person's own roles' folder, beside their settings file: None in tests, unless one
    /// gives them a settings file of their own.
    pub(super) fn personal_roles(&self) -> Option<PathBuf> {
        let settings = self.settings_file.as_deref()?;
        Some(settings.parent()?.join("roles"))
    }

    /// Reads the roles again: the project's, the person's and Cellix's own.
    pub(super) fn refresh_roles(&mut self) {
        let personal = self.personal_roles();
        let root = self.workspace.root();
        let mut roles = roles::find(root, personal.as_deref());
        // These are launch choices. Leave the files and the programs of live tabs alone.
        let installed = self.agents.installed_agents();
        for role in &mut roles {
            if let Some(pick) = self.settings.team_agents.get(&role.stem)
                && installed.iter().any(|o| !o.custom && o.program == *pick)
            {
                role.agent = Some(pick.clone());
            }
        }
        #[cfg(unix)]
        {
            // Moving the lead changes the record, never the role file written at approval.
            self.agents.harness = crate::harness_revisions::summary(root).map(|s| {
                if let (Some(stem), Some(lead)) = (&s.lead_stem, &s.lead)
                    && let Some(role) = roles
                        .iter_mut()
                        .find(|r| r.source == Source::Project && r.stem == *stem)
                {
                    role.agent = Some(lead.clone());
                }
                crate::agents::Harness {
                    workflow: s.workflow,
                    paused: s.paused,
                    lead: s.lead,
                    revision: s.revision,
                }
            });
        }
        self.agents.roles = roles;
    }

    /// A press on a role's row: its agent starts with the role's prompt, as from the + menu.
    /// One whose agent isn't installed says so, and starts nothing.
    pub(super) fn press_role(&mut self, index: usize) {
        let Some(role) = self.agents.roles.get(index).cloned() else {
            return;
        };
        match self.agents.role_program(&role) {
            (Some(program), true) => self.start_listed_role(&role.stem, program, &role.prompt),
            _ => self.say(format!(
                "{}'s agent isn't installed: Settings › Integrations says how",
                role.name
            )),
        }
    }

    /// The menu on a role's row: Start; Edit, which for a built-in copies it first to where
    /// the person picks; a copy to the other place it could be kept; and Delete…, greyed on a
    /// built-in, which has no file to delete.
    pub(super) fn open_role_menu(&mut self, index: usize, at: (u16, u16)) {
        let Some(role) = self.agents.roles.get(index) else {
            return;
        };
        let (_, installed) = self.agents.role_program(role);
        let yours = self.personal_roles().is_some();
        let copy = |to: Source, edit: bool| MenuAction::CopyRole {
            file: role.file.clone(),
            stem: role.stem.clone(),
            to,
            edit,
        };
        let edit = match &role.file {
            Some(path) => MenuItem::new("Edit", MenuAction::EditRole(path.clone())),
            None => MenuItem::submenu(
                "Edit",
                vec![
                    MenuItem::new("In This Project", copy(Source::Project, true)).detail("a copy"),
                    MenuItem::new("In All My Projects", copy(Source::Person, true))
                        .detail("a copy")
                        .when(yours),
                ],
            ),
        };
        let copy = match role.source {
            Source::Project => {
                MenuItem::new("Copy to All My Projects", copy(Source::Person, false)).when(yours)
            }
            Source::Person | Source::BuiltIn => {
                MenuItem::new("Copy to This Project", copy(Source::Project, false))
            }
        };
        let delete = role.file.clone().unwrap_or_default();
        let items = vec![
            MenuItem::new("Start", MenuAction::StartListedRole(index)).when(installed),
            edit.after_rule(),
            copy,
            MenuItem::new("Delete…", MenuAction::DeleteRole(delete))
                .after_rule()
                .when(role.file.is_some()),
        ];
        self.show_menu(at, items);
    }

    /// New Role… asks where the role is kept: in this project, or for all the person's.
    pub(super) fn ask_where_new_role(&mut self, at: (u16, u16)) {
        let items = vec![
            MenuItem::heading("New role for"),
            MenuItem::new("This Project", MenuAction::NewRole(Source::Project))
                .detail(".cellix/roles"),
            MenuItem::new("All My Projects", MenuAction::NewRole(Source::Person))
                .detail("~/.config/cellix/roles")
                .when(self.personal_roles().is_some()),
        ];
        self.show_menu(at, items);
        // It drops from the row's mark, its panel clear of the row it hangs from.
        let screen = Rect::new(0, 0, self.view.size.0, self.view.size.1);
        if let Overlay::Menu(menu) = &mut self.view.overlay {
            menu.hang(&*self.view.measure, screen);
        }
    }

    /// The folder roles kept at `source` go in, made where it isn't yet, with the folder it
    /// must stay inside: the project's, for its own.
    fn roles_folder(&self, source: Source) -> io::Result<PathBuf> {
        let root = self.workspace.root();
        let (folder, inside) = match source {
            Source::Project => (roles::project_folder(root), Some(root)),
            Source::Person => {
                let folder = self.personal_roles();
                let folder = folder.ok_or_else(|| io::Error::other("no home folder here"))?;
                (folder, None)
            }
            Source::BuiltIn => return Err(io::Error::other("built-in roles are Cellix's own")),
        };
        roles::make_folder(&folder, inside)?;
        Ok(folder)
    }

    /// Writes a new role from the template where `source` keeps them, under a name no role
    /// has, its agent the first installed, and opens it to edit.
    pub(super) fn new_role(&mut self, source: Source) {
        self.refresh_roles();
        let installed = self.agents.installed_agents();
        let agent = installed
            .iter()
            .filter(|o| !o.custom)
            .find_map(|o| AGENTS.iter().find(|(_, p)| *p == o.program))
            .map(|(_, program)| *program);
        // Every name: a new role mustn't hide a built-in one either.
        let taken: Vec<String> = self.agents.roles.iter().map(|r| r.name.clone()).collect();
        let written = self.roles_folder(source).and_then(|folder| {
            roles::write_new(&folder, NEW_ROLE_FILE, &taken, |name| {
                roles::template(name, agent)
            })
        });
        match written {
            Ok(path) => {
                self.refresh_roles();
                self.edit_role(&path);
            }
            Err(e) => self.say(format!("Could not make the role: {e}")),
        }
    }

    /// Copies a role where `to` keeps them: from its file, or a built-in's text. A copy of a
    /// built-in in the project hides the built-in one there. With `edit`, the copy opens:
    /// the binary's own role is never what's edited. It takes a name no role in that folder
    /// has, so it never writes over one.
    pub(super) fn copy_role(&mut self, file: Option<&Path>, stem: &str, to: Source, edit: bool) {
        let text = match file {
            Some(file) => std::fs::read_to_string(file),
            None => (roles::built_in_text(stem).map(str::to_string))
                .ok_or_else(|| io::Error::other("no such role")),
        };
        let written = text.and_then(|text| {
            let folder = self.roles_folder(to)?;
            let taken = roles::names_in(&folder);
            roles::write_new(&folder, stem, &taken, |_| text.clone())
        });
        self.refresh_roles();
        match written {
            Ok(path) if edit => self.edit_role(&path),
            Ok(_) => {
                let place = match to {
                    Source::Person => "all your projects",
                    _ => "this project",
                };
                self.say(format!("Copied the role to {place}"));
            }
            Err(e) => self.say(format!("Could not copy the role: {e}")),
        }
    }

    /// Opens a role's file in a tab.
    pub(super) fn edit_role(&mut self, path: &Path) {
        if let Err(e) = self.open(path) {
            self.say(format!("Could not open the role: {e}"));
            return;
        }
        let opened = self.state_id_of(path);
        if let Some(window) = &mut self.view.behalf {
            window.program = opened;
        }
    }

    /// Asks before deleting a role's file, as deleting any file does.
    pub(super) fn ask_delete_role(&mut self, path: PathBuf) {
        let Some(role) = self
            .agents
            .roles
            .iter()
            .find(|r| r.file.as_ref() == Some(&path))
        else {
            return;
        };
        self.put_question(Confirm {
            title: format!("Delete the role {}?", role.name),
            detail: format!("Its file, {}, goes. This can't be undone.", path.display()),
            buttons: vec![
                ("Delete", Choice::DeleteRole(path)),
                ("Cancel", Choice::Cancel),
            ],
            selected: 1,
        });
    }

    /// Deletes a role's file: only one the list has read a role from, never anything else.
    pub(super) fn delete_role(&mut self, path: &Path) {
        let listed = self
            .agents
            .roles
            .iter()
            .find(|r| r.file.as_deref() == Some(path));
        let Some(name) = listed.map(|r| r.name.clone()) else {
            return;
        };
        match std::fs::remove_file(path) {
            Ok(()) => self.say(format!("Deleted the role {name}")),
            Err(e) => self.say(format!("Could not delete the role: {e}")),
        }
        self.refresh_roles();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_input::{Mods, MouseEvent};
    use cellix_render::Paint;
    use std::fs;

    fn screen(app: &App) -> Grid {
        let mut grid = Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    fn click(app: &mut App, x: u16, y: u16, button: MouseKind) {
        for kind in [button, MouseKind::Up] {
            app.handle(Event::Mouse(MouseEvent {
                kind,
                x,
                y,
                fine_x: f32::from(x),
                fine_y: f32::from(y) + 0.5,
                mods: Mods::default(),
            }));
        }
    }

    /// The row of the screen that says `words`, and the column they start at: the last such
    /// row, as what a menu or a question shows stands under what it's over.
    fn place_of(grid: &Grid, words: &str) -> (u16, u16) {
        place_from(grid, words, 0)
    }

    /// The same, from column `from` on.
    fn place_from(grid: &Grid, words: &str, from: u16) -> (u16, u16) {
        try_place(grid, words, from).unwrap_or_else(|| panic!("no {words}: {}", grid.text()))
    }

    fn try_place(grid: &Grid, words: &str, from: u16) -> Option<(u16, u16)> {
        (0..grid.height()).rev().find_map(|y| {
            let row: String = grid.row_text(y).chars().skip(usize::from(from)).collect();
            let at = row.find(words)?;
            Some((from + row[..at].chars().count() as u16, y))
        })
    }

    /// Where the side pane's list says `words`: the welcome page beside it has a START too.
    fn in_pane(app: &App, grid: &Grid, words: &str) -> (u16, u16) {
        place_from(grid, words, pane_x(app))
    }

    fn pane_x(app: &App) -> u16 {
        app.dock_area().expect("the pane is open").x
    }

    /// A project with a role of its own, a home folder with one of the person's, and an app
    /// that counts Codex and Gemini CLI as installed, whatever this machine has. Its settings
    /// file, and so its own roles' folder, is in that home folder, never the real one.
    fn project() -> (tempfile::TempDir, tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let ours = roles::project_folder(dir.path());
        fs::create_dir_all(&ours).unwrap();
        let docs = "---\nagent: gemini\ndescription: keeps the docs true\n---\nRead the docs.\n";
        fs::write(ours.join("docs-keeper.md"), docs).unwrap();
        let theirs = roles::personal_folder(home.path());
        fs::create_dir_all(&theirs).unwrap();
        let plan = "---\nagent: claude\ndescription: plans the work\n---\nPlan it.\n";
        fs::write(theirs.join("planner.md"), plan).unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (150, 48));
        app.settings_file = Some(home.path().join(".config/cellix/settings.json"));
        app.agents.pretend_installed(&["codex", "gemini"]);
        app.run(Command::ListAgents);
        (dir, home, app)
    }

    /// The Agents tab lists the roles under START, as the + menu does: the project's, the
    /// person's and Cellix's own, each with its agent's mark, its name, where it lives at the
    /// row's end, and what it's for under it. One whose agent isn't installed (the person's
    /// Planner names Claude Code) is dimmed, saying so. A press on one starts its agent with
    /// its prompt, as the + menu's does; a press on the dimmed one starts nothing.
    #[cfg(unix)]
    #[test]
    fn the_agents_tab_lists_roles_with_where_they_live_and_a_press_starts_one() {
        let (dir, _home, mut app) = project();
        let grid = screen(&app);
        let rows: Vec<u16> = [
            "START",
            "Codex",
            "ROLES",
            "Docs keeper",
            "Planner",
            "Reviewer",
        ]
        .iter()
        .map(|words| in_pane(&app, &grid, words).1)
        .collect();
        assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "{rows:?}");
        let ends = |words: &str, end: &str| {
            let row = grid.row_text(in_pane(&app, &grid, words).1);
            assert!(
                row.trim_end().ends_with(end),
                "{words} ends with {end}: {row}"
            );
        };
        ends("Docs keeper", "this project");
        ends("Planner", "yours");
        ends("Reviewer", "built in");
        ends("Tester", "built in");
        let under = |words: &str| grid.row_text(in_pane(&app, &grid, words).1 + 1);
        assert!(under("Docs keeper").contains("keeps the docs true"));
        assert!(under("Reviewer").contains("reads the changes, leaves comments"));
        assert!(under("Planner").contains("not installed · plans the work"));
        let new = in_pane(&app, &grid, crate::agents::NEW_ROLE).1;
        assert!(new > in_pane(&app, &grid, "Tester").1);
        // Each has its agent's mark in the agent's colour; one not installed, the theme's
        // disabled colour.
        let marks: Vec<(Icon, Rgb)> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Icon { icon, color, .. } => Some((*icon, *color)),
                _ => None,
            })
            .collect();
        assert!(marks.contains(&crate::agents::mark("gemini", &app.view.theme)));
        let claude = crate::agents::mark("claude", &app.view.theme).0;
        assert!(
            marks.contains(&(claude, app.view.theme.disabled)),
            "{marks:?}"
        );

        // The dimmed one starts nothing, and says why.
        let (x, y) = in_pane(&app, &grid, "Planner");
        click(&mut app, x, y, MouseKind::Left);
        assert!(app.dock.sessions.is_empty(), "nothing started");
        // The project's own starts Gemini CLI with its prompt, given as the + menu gives it.
        let file = crate::app::start::tests::stand_in(&mut app, dir.path(), "keeper");
        let (x, y) = in_pane(&app, &grid, "Docs keeper");
        click(&mut app, x, y, MouseKind::Left);
        assert_eq!(app.dock.sessions.len(), 1);
        assert_eq!(app.dock.sessions[0].name, "Gemini CLI");
        assert_eq!(
            crate::app::start::tests::heard(&mut app, &file),
            "started\n--prompt-interactive=Read the docs.\n"
        );
    }

    /// New Role… asks where the role is kept in a menu that hangs from its row: it covers the
    /// words of the rows it stands on whole or clears them by 8 px. At the tour's size it opened
    /// 12 px right of the list's text column, so the W of WORKTREES and the m of main stuck out
    /// at its left and "8 changed" touched its right (0.39's 14-agents-new-role, #157).
    #[test]
    fn the_menu_new_role_opens_covers_or_clears_the_words_it_stands_on() {
        let (_dir, _home, mut app) = project();
        app.set_measure(std::rc::Rc::new(
            cellix_render::FontMeasure::new(17, 50).with_type_row(36),
        ));
        app.handle(Event::Resize(136, 46));
        // The tour's list has WORKTREES under the roles, main with 8 changes.
        app.agents.worktrees = vec![cellix_review::Worktree {
            path: PathBuf::from("/work"),
            branch: "main".to_string(),
            changes: 8,
        }];
        let grid = screen(&app);
        let (x, y) = in_pane(&app, &grid, crate::agents::NEW_ROLE);
        click(&mut app, x, y, MouseKind::Left);
        assert!(
            matches!(app.view.overlay, Overlay::Menu(_)),
            "the menu is open"
        );
        let grid = screen(&app);
        let hazards = crate::app::spacing_tests::layer_hazards(&app, &grid);
        assert!(hazards.is_empty(), "{hazards:#?}");
        // Moved along, it still opens under the row's mark it hangs from, and the same open
        // twice is the same place twice.
        let Overlay::Menu(menu) = &app.view.overlay else {
            panic!("the menu is open")
        };
        let first = menu.area();
        assert!(
            (first.x..first.right()).contains(&x),
            "the menu stands at {first:?}, the press was at column {x}"
        );
        assert!(first.y > y, "it hangs under the row it opened from");
        app.handle(Event::Key(cellix_input::KeyEvent::plain(
            cellix_input::Key::Esc,
        )));
        assert!(
            !matches!(app.view.overlay, Overlay::Menu(_)),
            "Escape puts it away"
        );
        click(&mut app, x, y, MouseKind::Left);
        let Overlay::Menu(again) = &app.view.overlay else {
            panic!("it opens again")
        };
        assert_eq!(again.area(), first, "the same open is the same place");
    }

    /// New Role… asks where the role is kept, writes a template there under a name no role
    /// has, and opens it to edit; the list then has it, saying where it lives. A second goes
    /// beside it as New role 2, the first left as it was.
    #[test]
    fn a_new_role_is_written_where_it_was_asked_for_and_opened() {
        let (dir, home, mut app) = project();
        let pick = |app: &mut App, label: &str| {
            let grid = screen(app);
            let (x, y) = in_pane(app, &grid, crate::agents::NEW_ROLE);
            click(app, x, y, MouseKind::Left);
            let Overlay::Menu(menu) = &app.view.overlay else {
                panic!("New Role… asks where: {}", screen(app).text())
            };
            assert!(menu.offers("This Project") && menu.offers("All My Projects"));
            let grid = screen(app);
            let (x, y) = place_of(&grid, label);
            click(app, x + 1, y, MouseKind::Left);
        };
        pick(&mut app, "This Project");
        let written = roles::project_folder(dir.path()).join("new-role.md");
        let text = fs::read_to_string(&written).unwrap();
        assert!(text.starts_with("---\nagent: codex\n"), "{text}");
        assert!(text.contains("\nname: New role\n"), "{text}");
        assert!(text.contains("\ndescription: "), "{text}");
        let open = app.editors[app.active()]
            .buffer
            .path()
            .map(Path::to_path_buf);
        assert_eq!(open.as_deref(), Some(written.as_path()), "opened to edit");
        let grid = screen(&app);
        let row = grid.row_text(in_pane(&app, &grid, "New role").1);
        assert!(row.trim_end().ends_with("this project"), "{row}");

        // For all the person's projects: in their own folder, beside the first's name.
        pick(&mut app, "All My Projects");
        let theirs = roles::personal_folder(home.path()).join("new-role-2.md");
        let text = fs::read_to_string(&theirs).unwrap();
        assert!(text.contains("\nname: New role 2\n"), "{text}");
        assert_eq!(
            fs::read_to_string(&written).unwrap().lines().nth(1),
            Some("agent: codex"),
            "the first left as it was"
        );
        assert!(
            !roles::project_folder(dir.path())
                .join("new-role-2.md")
                .exists()
        );
    }

    /// Right-clicks a role's row in the list, and says what its menu offers.
    fn role_menu(app: &mut App, words: &str) -> Vec<String> {
        let grid = screen(app);
        let (x, y) = in_pane(app, &grid, words);
        click(app, x, y, MouseKind::Right);
        let Overlay::Menu(menu) = &app.view.overlay else {
            panic!("a menu on {words}: {}", screen(app).text())
        };
        let offered = menu.labels().into_iter();
        offered.filter(|label| menu.offers(label)).collect()
    }

    /// Presses a menu's row, or a question's button, by its words.
    fn choose(app: &mut App, words: &str) {
        let grid = screen(app);
        let (x, y) = place_of(&grid, words);
        click(app, x + 1, y, MouseKind::Left);
    }

    /// Editing a built-in role copies it first, to the project or to the person's, as they
    /// pick from Edit's own rows; the copy is what opens, and the list has it in the built-in's
    /// place. Its menu also starts it and copies it to the project, and Delete… is greyed, as a
    /// built-in has no file of its own.
    #[test]
    fn editing_a_built_in_role_copies_it_first() {
        let (dir, _home, mut app) = project();
        let offered = role_menu(&mut app, "Tester");
        for label in ["Start", "Edit", "Copy to This Project"] {
            assert!(offered.iter().any(|o| o == label), "{label}: {offered:?}");
        }
        assert!(
            !offered.iter().any(|o| o.starts_with("Delete")),
            "{offered:?}"
        );
        choose(&mut app, "Edit");
        choose(&mut app, "In This Project");
        let copy = roles::project_folder(dir.path()).join("tester.md");
        assert_eq!(
            fs::read_to_string(&copy).unwrap(),
            roles::built_in_text("tester").unwrap()
        );
        let open = app.editors[app.active()]
            .buffer
            .path()
            .map(Path::to_path_buf);
        assert_eq!(open.as_deref(), Some(copy.as_path()), "the copy opens");
        let grid = screen(&app);
        let row = grid.row_text(in_pane(&app, &grid, "Tester").1);
        assert!(row.trim_end().ends_with("this project"), "{row}");
    }

    /// A project's role copies to the person's, for all their projects, and theirs to the
    /// project, each under its own name and text; neither opens, and the one copied stays.
    #[test]
    fn a_role_copies_to_the_other_place_it_can_be_kept() {
        let (dir, home, mut app) = project();
        let offered = role_menu(&mut app, "Docs keeper");
        assert!(
            offered.iter().any(|o| o == "Copy to All My Projects"),
            "{offered:?}"
        );
        choose(&mut app, "Copy to All My Projects");
        let ours = roles::project_folder(dir.path()).join("docs-keeper.md");
        let copied = roles::personal_folder(home.path()).join("docs-keeper.md");
        assert_eq!(fs::read(&copied).unwrap(), fs::read(&ours).unwrap());
        assert!(app.editors.is_empty(), "nothing opens");
        let offered = role_menu(&mut app, "Planner");
        assert!(
            offered.iter().any(|o| o == "Copy to This Project"),
            "{offered:?}"
        );
        choose(&mut app, "Copy to This Project");
        let copied = roles::project_folder(dir.path()).join("planner.md");
        let theirs = roles::personal_folder(home.path()).join("planner.md");
        assert_eq!(fs::read(&copied).unwrap(), fs::read(&theirs).unwrap());
        let grid = screen(&app);
        let row = grid.row_text(in_pane(&app, &grid, "Planner").1);
        assert!(row.trim_end().ends_with("this project"), "{row}");
    }

    /// Delete… on a role that's a file asks first, as deleting a file does, and Delete takes
    /// only that file; Cancel leaves it. The built-in Reviewer can't be deleted at all.
    #[test]
    fn delete_removes_only_a_roles_own_file() {
        let (dir, home, mut app) = project();
        let docs = roles::project_folder(dir.path()).join("docs-keeper.md");
        let planner = roles::personal_folder(home.path()).join("planner.md");
        let delete = |app: &mut App, words: &str, answer: &str| {
            let offered = role_menu(app, words);
            assert!(offered.iter().any(|o| o == "Edit"), "{offered:?}");
            choose(app, "Delete…");
            assert!(app.asking(), "it asks first: {}", screen(app).text());
            let grid = screen(app);
            assert!(grid.text().contains(&format!("Delete the role {words}?")));
            choose(app, answer);
        };
        delete(&mut app, "Planner", "Cancel");
        assert!(planner.exists(), "Cancel leaves it");
        delete(&mut app, "Docs keeper", "Delete");
        assert!(!docs.exists(), "the project's role is gone");
        assert!(planner.exists(), "and nothing else");
        assert!(
            roles::project_folder(dir.path()).exists(),
            "its folder stays"
        );
        // Its row is gone; the built-in one can't be deleted.
        assert!(try_place(&screen(&app), "Docs keeper", pane_x(&app)).is_none());
        let offered = role_menu(&mut app, "Reviewer");
        assert!(
            !offered.iter().any(|o| o.starts_with("Delete")),
            "{offered:?}"
        );
        choose(&mut app, "Delete…");
        assert!(!app.asking(), "no Delete to press on a built-in");
        assert!(try_place(&screen(&app), "Reviewer", pane_x(&app)).is_some());
    }

    /// HARNESS stands over START. With no harness approved here, its one row sets one up,
    /// "none yet" at its end and what a harness is under it, and a press opens the Project
    /// setup page on an existing project's first screen. With one approved, the row names its workflow in words, says it's
    /// running, has a Manage button, and under it who leads and the revision; a press on it
    /// opens Manage harness, a page, and starts no terminal.
    #[cfg(unix)]
    #[test]
    fn the_harness_group_sets_one_up_or_manages_the_one_approved() {
        let (dir, _home, mut app) = project();
        let grid = screen(&app);
        let (_, heading) = in_pane(&app, &grid, "HARNESS");
        let (x, row) = in_pane(&app, &grid, crate::agents::SET_UP_HARNESS);
        assert!(heading < row && row < in_pane(&app, &grid, "START").1);
        assert!(grid.row_text(row).trim_end().ends_with("none yet"));
        let under = grid.row_text(row + 1);
        assert!(under.contains("How the agents work here"), "{under}");
        click(&mut app, x, row, MouseKind::Left);
        let page = app.setup_page.as_ref().expect("the Project setup page");
        assert_eq!(page.step, crate::setup_page::Step::Choose);
        assert!(app.dock.sessions.is_empty(), "no terminal setup");
        assert!(!dir.path().join(crate::harness::FILE_NAME).exists());

        let (_dir, _home, mut app) = project();
        app.agents.harness = Some(crate::agents::Harness {
            workflow: Some("independent-review".to_string()),
            paused: false,
            lead: Some("codex".to_string()),
            revision: "0123456789abcdef0123".to_string(),
        });
        let grid = screen(&app);
        assert!(try_place(&grid, crate::agents::SET_UP_HARNESS, pane_x(&app)).is_none());
        let (_, row) = in_pane(&app, &grid, "Lead + reviewer");
        let said = grid.row_text(row);
        assert!(said.contains("running"), "{said}");
        assert!(said.contains(crate::agents::MANAGE), "{said}");
        let under = grid.row_text(row + 1);
        assert!(
            under.contains("Lead Codex · revision 0123456789ab"),
            "{under}"
        );
        assert!(
            !under.contains("0123456789abc"),
            "twelve of the revision's digits"
        );
        // Manage opens Manage harness, a page, and no terminal: here, where the group's
        // harness is only pretended, the page says there's no approved one to manage.
        let (x, _) = in_pane(&app, &grid, crate::agents::MANAGE);
        click(&mut app, x + 1, row, MouseKind::Left);
        assert!(app.dock.sessions.is_empty(), "no terminal");
        let said = app.message.borrow().clone();
        assert!(said.contains("no approved harness"), "{said}");
    }

    /// The words the HARNESS group gives each workflow.
    #[test]
    fn workflows_are_named_in_words() {
        use crate::agents::workflow_words;
        assert_eq!(workflow_words(None), "Single lead");
        assert_eq!(
            workflow_words(Some("independent-review")),
            "Lead + reviewer"
        );
        assert_eq!(workflow_words(Some("native-design")), "Lead + designer");
        assert_eq!(workflow_words(Some("data-audit")), "Data audit");
    }
}
