//! The page of a window with nothing open: what this workspace knows for it, and what its
//! rows do. Its words, places and drawing are `cellix_components::start_page`.

use std::path::{Path, PathBuf};

use cellix_components::start_page::{Do, StartPage};
use cellix_input::Command;
use cellix_wire::start_page::{AGENTS_SHOWN, Page, Press, RECENT_SHOWN, Recent};

use super::{App, Session, WorkspaceRequest};

/// What opened from a press on the page, for the window that pressed.
pub(crate) enum Opened {
    Nothing,
    Path(PathBuf),
    Workspace(WorkspaceRequest),
}

impl App {
    pub(crate) fn start_facts(&self) -> Page {
        let root = self.workspace.root();
        let running = self.dock.sessions.iter().find(|s| Session::agent(s));
        Page {
            running: running.map(|agent| agent.name.clone()),
            vscode: self.vscode_found && self.settings.vscode_imported != Some(true),
            agents: (self.start_agents().into_iter())
                .map(|(name, _, like)| (name, like))
                .collect(),
            // On a file, or waiting to go with the next review.
            commented: !self.threads.is_empty()
                || self.comments.lock().is_ok_and(|c| !c.is_empty()),
            harness: self.agents.harness.is_some(),
            tracked: self.compass.tracked(root).is_some(),
            recent: (self.start_recent().into_iter())
                .map(|(path, _)| self.recent_shown(&path))
                .collect(),
        }
    }

    /// The agents found here that the page starts: each one's name, program and mark.
    fn start_agents(&self) -> Vec<(String, String, String)> {
        (self.agents.installed_agents().iter())
            .filter(|o| o.program != crate::agents::SHELL.1)
            .take(AGENTS_SHOWN)
            .map(|o| (o.name.clone(), o.program.clone(), o.like.clone()))
            .collect()
    }

    fn start_recent(&self) -> Vec<(PathBuf, bool)> {
        let recent = &self.workflow.recent;
        recent.newest(self.workspace.root(), RECENT_SHOWN)
    }

    fn recent_shown(&self, path: &Path) -> Recent {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let within = (path.parent())
            .map(|parent| crate::recent::written(parent, self.home.as_deref()))
            .unwrap_or_default();
        Recent { name, within }
    }

    /// The page as this view has it.
    pub(super) fn welcome<'a>(&self, page: &'a Page) -> StartPage<'a> {
        let elsewhere = if self.desktop_command(Command::OpenWorkspace) {
            cellix_components::start_page::in_switcher
        } else {
            |_: Command| false
        };
        StartPage {
            page,
            main: self.main_area(),
            beside: self.dock.session().is_some(),
            compact: self.compact(),
            elsewhere,
        }
    }

    /// Runs the action of an empty window under a click.
    pub(super) fn click_welcome(&mut self, x: u16, y: u16) -> bool {
        if !self.editors.is_empty() {
            return false;
        }
        let page = self.start_facts();
        let Some(what) = self.welcome(&page).hit(x, y) else {
            return false;
        };
        match what {
            Do::Run(command) => self.run_here(command),
            Do::Agent(at) => {
                if let Some((_, program, _)) = self.start_agents().get(at).cloned() {
                    self.open_agent(&program);
                }
            }
            Do::Recent(at) => {
                if let Some((path, folder)) = self.start_recent().get(at).cloned() {
                    self.open_recent_entry(&path, folder);
                }
            }
        }
        true
    }

    /// A press on the page `sent` to a window drawn from data.
    pub(crate) fn state_start_press(
        &mut self,
        sent: Option<&Page>,
        press: Press,
    ) -> Result<Opened, String> {
        // New Document and the guide are the palette's too, with files open.
        let none = Page::default();
        let sent = sent.unwrap_or(&none);
        let moved = || "The start page changed. Look again before pressing".to_string();
        match press {
            Press::Agent(at, name) => {
                let at = usize::from(at);
                let shown = sent.agents.get(at).filter(|(shown, _)| *shown == name);
                let here = self.start_agents().into_iter().nth(at);
                let (_, program, _) = here
                    .filter(|(name, _, like)| shown == Some(&(name.clone(), like.clone())))
                    .ok_or_else(moved)?;
                self.open_agent(&program);
                Ok(Opened::Nothing)
            }
            Press::Recent(at, entry) => {
                let at = usize::from(at);
                let shown = sent.recent.get(at).is_some_and(|shown| *shown == entry);
                let (path, folder) = (self.start_recent().into_iter().nth(at))
                    .filter(|(path, _)| shown && self.recent_shown(path) == entry)
                    .ok_or_else(moved)?;
                Ok(match self.pick_recent(&path, folder)? {
                    Some(request) => Opened::Workspace(request),
                    None => Opened::Path(path),
                })
            }
            Press::NewDocument(name) => self.new_document(&name).map(Opened::Path),
            Press::Guide => self.open_guide().map(Opened::Path),
            Press::ImportVsCode => {
                self.run_here(Command::ImportVsCode);
                Ok(Opened::Nothing)
            }
            Press::Unknown => Err("Not something this server does".into()),
        }
    }

    /// Makes a file of this name in the workspace's folder and opens it, as New Document's
    /// prompt does. One that's there already is opened.
    fn new_document(&mut self, name: &str) -> Result<PathBuf, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the document a name".into());
        }
        let path = self.workspace.root().join(name);
        match self.workspace.create_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(format!("Could not make {name}: {e}"));
            }
            _ => {}
        }
        let opened = self.open(&path);
        self.explorer.refresh(&self.workspace);
        opened.map_err(|e| format!("Could not open {name}: {e}"))?;
        Ok(path)
    }

    pub(super) fn open_guide(&mut self) -> Result<PathBuf, String> {
        let folder = self.built_folder.with_file_name("guide");
        let path = crate::guide::write(&folder)
            .and_then(|path| self.open(&path).map(|_| path))
            .map_err(|e| format!("Could not open the guide: {e}"))?;
        Ok(path)
    }
}

/// The page's parts, as the tests of it name them.
#[cfg(test)]
impl App {
    pub(super) fn welcome_lead(&self) -> String {
        self.welcome(&self.start_facts()).lead()
    }

    pub(super) fn welcome_top(&self) -> u16 {
        self.welcome(&self.start_facts()).top()
    }

    pub(super) fn welcome_box(&self) -> cellix_render::Rect {
        self.welcome(&self.start_facts()).start()
    }

    pub(super) fn welcome_rows(&self) -> Vec<(u16, &'static str, Option<&'static str>, Command)> {
        self.welcome(&self.start_facts()).rows()
    }

    pub(super) fn welcome_walk(&self) -> Vec<cellix_components::start_page::Row> {
        self.welcome(&self.start_facts()).walk()
    }
}

#[cfg(test)]
impl App {
    /// What was opened lately, the last first, and the agents found, for a test's page.
    pub(crate) fn pretend_start(&mut self, folders: &[&Path], agents: &[&'static str]) {
        for folder in folders.iter().rev() {
            self.workflow.recent.opened_folder(folder);
        }
        self.agents.pretend_installed(agents);
    }
}
