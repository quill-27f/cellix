//! The Explorer's right-click menu, pressed in a window drawn from data.

use std::path::{Component, Path, PathBuf};

use cellix_wire::explorer::{Facts, MOST, Press};
use cellix_wire::files::Open;
use cellix_wire::state::ObjectId;

use super::App;

/// A name or path from a window, which must stay under the folder it's taken from.
fn under(name: &str) -> Result<&Path, String> {
    let path = Path::new(name);
    let inside = path.components().all(|c| matches!(c, Component::Normal(_)));
    (inside && !name.contains('\0'))
        .then_some(path)
        .ok_or_else(|| "Keep it inside the project".into())
}

impl App {
    /// What the menu offers in this view's window.
    pub(crate) fn state_explorer_facts(&self) -> Facts {
        Facts {
            held: self.file_clip.is_some(),
            opens: self.view.files_to_client,
            remote: self.view.files_to_client && self.view.files_remote,
            transfers: crate::transfer::supported(),
            moving: self.transfer_waiting(),
            heard: self.ide_hears(),
        }
    }

    fn state_entry(&self, path: &str) -> Result<PathBuf, String> {
        let root = self.workspace.root();
        Ok(match path {
            "" => root.to_path_buf(),
            path => root.join(under(path)?),
        })
    }

    fn state_entries(&self, paths: &[String]) -> Result<Vec<PathBuf>, String> {
        if paths.is_empty() || paths.len() > MOST {
            return Err("Choose some files first".into());
        }
        paths.iter().map(|path| self.state_entry(path)).collect()
    }

    /// Does what was pressed, and the document it made, for the window to put in front.
    pub(crate) fn state_explorer_press(
        &mut self,
        press: Press,
    ) -> Result<Option<ObjectId>, String> {
        match press {
            Press::New { dir, name, folder } => {
                let name = name.trim();
                if name.is_empty() {
                    return Ok(None);
                }
                let path = self.state_entry(&dir)?.join(under(name)?);
                let made = match folder {
                    true if path.exists() => Err(std::io::ErrorKind::AlreadyExists.into()),
                    true => self.workspace.create_dir(&path),
                    false => self.workspace.create_file(&path),
                };
                made.map_err(|e| format!("Could not make {name}: {e}"))?;
                self.explorer.refresh(&self.workspace);
                if folder {
                    return Ok(None);
                }
                self.open(&path)
                    .map_err(|e| format!("Could not open {name}: {e}"))?;
                Ok(self.state_id_of(&path))
            }
            Press::Rename { path, name } => {
                let name = name.trim();
                let from = self.state_entry(&path)?;
                if path.is_empty() {
                    return Err("The project's own folder can't be renamed here".into());
                }
                let to = from.with_file_name("").join(under(name)?);
                if name.is_empty() || to == from {
                    return Ok(None);
                }
                (self.workspace.rename(&from, &to))
                    .map_err(|e| format!("Could not rename {path}: {e}"))?;
                self.explorer.refresh(&self.workspace);
                Ok(None)
            }
            Press::Delete(paths) => {
                let targets = self.state_entries(&paths)?;
                if paths.iter().any(String::is_empty) {
                    return Err("The project's own folder can't be deleted here".into());
                }
                self.ask_delete(targets);
                Ok(None)
            }
            Press::Copy { paths, cut } => {
                let files = self.state_entries(&paths)?;
                self.copy_files(files.into_iter().filter(|p| p.is_file()).collect(), cut);
                Ok(None)
            }
            Press::Paste(dir) => {
                let dir = self.state_entry(&dir)?;
                if !dir.is_dir() {
                    return Err("That folder has gone".into());
                }
                self.paste_files_into_checked(dir);
                Ok(None)
            }
            Press::Paths { paths, relative } => {
                let paths = self.state_entries(&paths)?;
                self.copy_paths(&paths, relative);
                Ok(None)
            }
            Press::Offer { open, path } => {
                let path = self.state_entry(&path)?;
                if !self.view.files_to_client || open == Open::Unknown {
                    return Err("This window can't open files on its computer".into());
                }
                if !path.exists() {
                    return Err("That file has gone".into());
                }
                self.view.file_offer = Some((open, path));
                Ok(None)
            }
            Press::SaveToLocal(path) => {
                let path = self.state_entry(&path)?;
                self.save_path_to_local(path);
                Ok(None)
            }
            Press::Receive { dir, local } => {
                let dir = self.state_entry(&dir)?;
                if !crate::transfer::supported() {
                    return Err(crate::transfer::missing());
                }
                if !dir.is_dir() {
                    return Err("That folder has gone".into());
                }
                self.receive_files_from(&local, dir);
                Ok(None)
            }
            Press::StopTransfer => {
                self.stop_transfer();
                Ok(None)
            }
            Press::Unknown => Err("Update the server to do that in the Explorer".into()),
        }
    }
}
