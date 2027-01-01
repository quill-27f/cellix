//! The menus of a state window's tabs: the rows of a program's that only the workspace can
//! make, and what a file's do.
use cellix_wire::state::ObjectId;

use super::state_agents::kept;
use super::{App, Open};
use crate::menu::Item as MenuItem;

impl App {
    /// The rows of the menu of program `id`'s tab, without the ones a window makes itself: its
    /// name, which a prompt asks for, where its pane is, and Close Tab.
    pub(crate) fn state_tab_menu(&self, id: ObjectId) -> Result<Vec<MenuItem>, String> {
        let index = (self.dock.sessions.iter().position(|s| s.object == id))
            .ok_or("That tab was closed")?;
        let mut rows = kept(self.session_rows(index));
        let mut machine = kept(self.machine_rows(index)).into_iter();
        rows.extend(machine.next().map(MenuItem::after_rule));
        rows.extend(machine);
        Ok(rows)
    }

    /// Closes every file but `keep` that has nothing to lose, as Close Others and Close All do.
    pub(crate) fn state_close_others(&mut self, keep: Option<ObjectId>) -> Result<(), String> {
        if keep.is_some_and(|id| self.state_index(id).is_none()) {
            return Err("That file was closed".into());
        }
        // What has come from a kernel is saved first, or makes its notebook unsaved.
        self.save_results();
        let plan = self.plan.as_ref().map(|plan| plan.path.clone());
        let closing: Vec<ObjectId> = (self.editors.iter())
            .filter(|e| {
                let plan = plan.is_some() && e.buffer.path() == plan.as_deref();
                !(Some(e.object) == keep || self.notebook_busy(e) || e.buffer.is_dirty() || plan)
            })
            .map(|e| e.object)
            .collect();
        for id in &closing {
            self.state_close(*id, false)?;
        }
        let left = self
            .editors
            .len()
            .saturating_sub(usize::from(keep.is_some()));
        if left > 0 {
            self.say(format!(
                "{left} tabs with unsaved edits or running cells stayed open"
            ));
        } else if !closing.is_empty() {
            self.say("Closed");
        }
        Ok(())
    }

    pub(crate) fn state_copy_path(&mut self, id: ObjectId, relative: bool) -> Result<(), String> {
        let path = self.state_tab_file(id)?;
        if relative {
            self.copy_text(self.relative(&path), "Copied the relative path");
        } else {
            self.copy_text(path.display().to_string(), "Copied the path");
        }
        Ok(())
    }

    /// Hands the file to the window's own computer, as the Explorer's menu does.
    pub(crate) fn state_offer_file(&mut self, id: ObjectId, open: Open) -> Result<(), String> {
        let path = self.state_tab_file(id)?;
        if !self.view.files_to_client || open == Open::Unknown {
            return Err("This window can't open files on its computer".into());
        }
        if !path.exists() {
            return Err("That file has gone".into());
        }
        self.view.file_offer = Some((open, path));
        Ok(())
    }

    pub(super) fn state_tab_file(&self, id: ObjectId) -> Result<std::path::PathBuf, String> {
        let buffer = self.state_buffer(id).ok_or("That file was closed")?;
        Ok(buffer.path().ok_or("Save the file first")?.to_path_buf())
    }
}
