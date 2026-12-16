//! Preferences: Import VS Code Settings and Keybindings, and the welcome page's row that runs
//! it. What is read and converted is `crate::vscode_import`'s.

use super::*;
use crate::keys::Bindings;
use crate::vscode_import::{self, Imported};

impl App {
    /// Finds VS Code's user folder under the home folder and brings across what Cellix has an
    /// equal for, saying what came and what had none.
    pub(super) fn import_vscode(&mut self) {
        if self.view.client_keyboard {
            self.view.request_import = true;
            self.view.awaiting_import = true;
            return;
        }
        let found = crate::settings::home().and_then(|home| vscode_import::find(&home));
        let Some(folder) = found else {
            self.say("No VS Code settings or keybindings found on this machine");
            return;
        };
        let imported = vscode_import::read_folder(&folder);
        self.apply_import(imported);
    }

    pub(crate) fn client_import(&mut self, data: Option<String>) {
        if !std::mem::take(&mut self.view.awaiting_import) {
            return;
        }
        let Some(mut imported) = data.and_then(|s| serde_json::from_str::<Imported>(&s).ok())
        else {
            self.say("No VS Code settings or keybindings found on this device");
            return;
        };
        // A client cannot supply arbitrary settings (in particular commands
        // or language servers) via the import reply.
        imported.settings.retain(|name, _| {
            matches!(
                name.as_str(),
                "word_wrap"
                    | "minimap"
                    | "cursor_blink"
                    | "sticky_scroll"
                    | "sticky_scroll_lines"
                    | "bracket_pairs"
                    | "inlay_hints"
                    | "format_on_save"
                    | "auto_save"
                    | "auto_save_delay"
            )
        });
        self.apply_import(imported);
    }

    /// Keeps what was read, and saves it beside the person's own settings.
    pub(super) fn apply_import(&mut self, imported: Imported) {
        if imported.is_empty() {
            self.say("VS Code's files held nothing Cellix has an equal for");
            self.settings.vscode_imported = Some(true);
            let _ = self.store_keyboard("vscode_imported", true.into());
            return;
        }
        let (settings, keys, left) = (imported.settings, imported.keybindings, imported.left);
        let (set, bound) = (settings.len(), keys.len());
        for (name, value) in &settings {
            if !self.view.client_keyboard || name != "cursor_blink" {
                let _ = self.store_setting(name, value.clone());
            }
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
            let _ = self.store_keyboard("keybindings", all.into());
        }
        self.settings.vscode_imported = Some(true);
        let _ = self.store_keyboard("vscode_imported", true.into());
        let more = match left {
            0 => String::new(),
            n => format!(", {n} with nothing in Cellix to take them"),
        };
        self.say(format!(
            "Imported {set} settings and {bound} keybindings from VS Code{more}"
        ));
    }
}
