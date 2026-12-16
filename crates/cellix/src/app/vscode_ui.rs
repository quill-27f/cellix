//! Preferences: Import VS Code Settings and Keybindings, and the welcome page's row that runs
//! it. What is read and converted is `crate::vscode_import`'s.

use super::*;
use crate::keys::Bindings;
use crate::vscode_import::{self, Imported};

impl App {
    /// Finds VS Code's user folder under the home folder and brings across what Cellix has an
    /// equal for, saying what came and what had none.
    pub(super) fn import_vscode(&mut self) {
        let found = crate::settings::home().and_then(|home| vscode_import::find(&home));
        let Some(folder) = found else {
            self.say("No VS Code settings or keybindings found on this machine");
            return;
        };
        let imported = vscode_import::read_folder(&folder);
        self.apply_import(imported);
    }

    /// Keeps what was read, and saves it beside the person's own settings.
    pub(super) fn apply_import(&mut self, imported: Imported) {
        if imported.is_empty() {
            self.say("VS Code's files held nothing Cellix has an equal for");
            self.settings.vscode_imported = Some(true);
            let _ = self.store_setting("vscode_imported", true.into());
            return;
        }
        let (settings, keys, left) = (imported.settings, imported.keybindings, imported.left);
        let (set, bound) = (settings.len(), keys.len());
        for (name, value) in &settings {
            let _ = self.store_setting(name, value.clone());
        }
        if let Ok(overlay) = serde_json::from_value::<Settings>(settings.into()) {
            self.settings.merge(overlay);
        }
        if !keys.is_empty() {
            for (name, keys) in keys {
                self.settings
                    .keybindings
                    .remove(crate::palette::bare(&name));
                self.settings.keybindings.insert(name, keys);
            }
            self.workflow.keys = Bindings::new(&self.settings.keybindings);
            self.refresh_shortcuts();
            let all: serde_json::Map<String, serde_json::Value> = self
                .settings
                .keybindings
                .iter()
                .map(|(name, keys)| (name.clone(), keys.clone().into()))
                .collect();
            let _ = self.store_setting("keybindings", all.into());
        }
        self.settings.vscode_imported = Some(true);
        let _ = self.store_setting("vscode_imported", true.into());
        let more = match left {
            0 => String::new(),
            n => format!(", {n} with nothing in Cellix to take them"),
        };
        self.say(format!(
            "Imported {set} settings and {bound} keybindings from VS Code{more}"
        ));
    }
}
