//! Brings a person's VS Code settings and keybindings across: Cellix aims to be as close to
//! VS Code as it can be, so someone coming from it shouldn't have to set up again. Reads the
//! user's `settings.json` and `keybindings.json` (JSON with comments, as VS Code writes them)
//! and keeps what Cellix has an equal for: the rest is counted and left.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// What was found in a VS Code user folder, in Cellix's own terms.
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Imported {
    /// Settings by their Cellix key, as `settings.json` has them.
    pub settings: Map<String, Value>,
    /// Keys by the palette's name for the command, as `keybindings` has them.
    pub keybindings: HashMap<String, Vec<String>>,
    /// VS Code settings and bindings with nothing in Cellix to take them.
    pub left: usize,
}

impl Imported {
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.keybindings.is_empty()
    }
}

/// The folders VS Code and its builds keep a user's files in, from a home folder.
fn user_folders(home: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for name in ["Code", "Code - Insiders", "VSCodium"] {
        found.push(
            home.join("Library/Application Support")
                .join(name)
                .join("User"),
        );
        found.push(home.join(".config").join(name).join("User"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        found.push(PathBuf::from(appdata).join("Code/User"));
    }
    found
}

/// The first VS Code user folder under `home` that has a settings or keybindings file.
pub fn find(home: &Path) -> Option<PathBuf> {
    user_folders(home).into_iter().find(|folder| {
        folder.join("settings.json").is_file() || folder.join("keybindings.json").is_file()
    })
}

/// Everything importable in a VS Code user folder.
pub fn read_folder(folder: &Path) -> Imported {
    let mut imported = Imported::default();
    if let Ok(text) = std::fs::read_to_string(folder.join("settings.json")) {
        let (settings, left) = convert_settings(&text);
        imported.settings = settings;
        imported.left += left;
    }
    if let Ok(text) = std::fs::read_to_string(folder.join("keybindings.json")) {
        let (keys, left) = convert_keybindings(&text);
        imported.keybindings = keys;
        imported.left += left;
    }
    imported
}

/// JSON with the comments and trailing commas VS Code allows taken out, strings untouched.
pub fn strip_comments(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 1;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        } else {
            out.push(c);
        }
        i += 1;
    }
    // A comma before a closing bracket.
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    let mut in_string = false;
    for (i, c) in chars.iter().enumerate() {
        if in_string {
            if *c == '"' && chars[i.saturating_sub(1)] != '\\' {
                in_string = false;
            }
            cleaned.push(*c);
            continue;
        }
        if *c == '"' {
            in_string = true;
        }
        if *c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if matches!(next, Some(']' | '}')) {
                continue;
            }
        }
        cleaned.push(*c);
    }
    cleaned
}

/// VS Code's settings, as Cellix keys them, and how many were left.
pub fn convert_settings(text: &str) -> (Map<String, Value>, usize) {
    let Ok(Value::Object(theirs)) = serde_json::from_str::<Value>(&strip_comments(text)) else {
        return (Map::new(), 0);
    };
    let mut ours = Map::new();
    let mut left = 0;
    for (key, value) in &theirs {
        let converted: Option<(&str, Value)> = match (key.as_str(), value) {
            ("editor.wordWrap", Value::String(mode)) => {
                Some(("word_wrap", Value::Bool(mode != "off")))
            }
            ("editor.minimap.enabled", Value::Bool(on)) => Some(("minimap", Value::Bool(*on))),
            ("editor.cursorBlinking", Value::String(mode)) => {
                Some(("cursor_blink", Value::Bool(mode != "solid")))
            }
            ("editor.stickyScroll.enabled", Value::Bool(on)) => {
                Some(("sticky_scroll", Value::Bool(*on)))
            }
            ("editor.stickyScroll.maxLineCount", Value::Number(count)) => {
                Some(("sticky_scroll_lines", Value::Number(count.clone())))
            }
            ("editor.bracketPairColorization.enabled", Value::Bool(on)) => {
                Some(("bracket_pairs", Value::Bool(*on)))
            }
            ("editor.inlayHints.enabled", Value::String(mode)) => {
                Some(("inlay_hints", Value::Bool(mode != "off")))
            }
            ("editor.formatOnSave", Value::Bool(on)) => Some(("format_on_save", Value::Bool(*on))),
            ("files.autoSave", Value::String(mode)) => {
                let mode = match mode.as_str() {
                    "afterDelay" => "after_delay",
                    "onFocusChange" | "onWindowChange" => "on_focus_change",
                    _ => "off",
                };
                Some(("auto_save", Value::String(mode.to_string())))
            }
            ("files.autoSaveDelay", Value::Number(ms)) => {
                Some(("auto_save_delay", Value::Number(ms.clone())))
            }
            _ => None,
        };
        match converted {
            Some((name, value)) => {
                ours.insert(name.to_string(), value);
            }
            // Only what a person set that Cellix has no equal for; VS Code's own extension
            // settings (`[lang]` blocks, `extensions.*`) aren't counted as a loss.
            None if key.starts_with("editor.") || key.starts_with("files.") => left += 1,
            None => {}
        }
    }
    (ours, left)
}

/// The palette's name for what each VS Code command id does.
const MAP: &[(&str, &str)] = &[
    ("workbench.action.files.save", "File: Save"),
    (
        "workbench.action.files.newUntitledFile",
        "File: New Document",
    ),
    ("workbench.action.quickOpen", "Navigate: Go to File"),
    ("workbench.action.showCommands", "View: Show All Commands"),
    (
        "workbench.action.openSettings",
        "Preferences: Open Settings",
    ),
    ("workbench.action.closeActiveEditor", "View: Close Tab"),
    ("workbench.action.nextEditor", "View: Next Tab"),
    ("workbench.action.previousEditor", "View: Previous Tab"),
    ("workbench.action.splitEditor", "View: Split Pane"),
    ("workbench.action.focusNextGroup", "View: Focus Next Pane"),
    (
        "workbench.action.toggleSidebarVisibility",
        "View: Toggle Sidebar",
    ),
    (
        "workbench.action.terminal.toggleTerminal",
        "View: Toggle Terminal",
    ),
    ("workbench.action.terminal.new", "Terminal: New Terminal"),
    ("workbench.action.findInFiles", "Search: Find in Project"),
    (
        "workbench.action.replaceInFiles",
        "Search: Replace in Project",
    ),
    ("workbench.action.gotoLine", "Navigate: Go to Line"),
    (
        "workbench.action.gotoSymbol",
        "Navigate: Go to Symbol in Editor",
    ),
    ("workbench.action.navigateBack", "Navigate: Go Back"),
    ("workbench.action.navigateForward", "Navigate: Go Forward"),
    ("workbench.action.zoomIn", "View: Larger Interface"),
    ("workbench.action.zoomOut", "View: Smaller Interface"),
    ("workbench.action.zoomReset", "View: Reset Interface Size"),
    ("workbench.view.scm", "View: Show Source Control"),
    (
        "workbench.action.tasks.runTask",
        "Tasks: Run Project Command…",
    ),
    ("workbench.action.tasks.build", "Tasks: Run Build Task"),
    ("actions.find", "Edit: Find in File"),
    ("editor.action.startFindReplace", "Edit: Replace in File"),
    ("editor.action.commentLine", "Edit: Toggle Comment"),
    ("editor.action.copyLinesDownAction", "Edit: Duplicate Line"),
    ("editor.action.moveLinesUpAction", "Edit: Move Line Up"),
    ("editor.action.moveLinesDownAction", "Edit: Move Line Down"),
    ("editor.action.deleteLines", "Edit: Delete Line"),
    ("editor.action.insertLineAfter", "Edit: Insert Line Below"),
    ("editor.action.insertLineBefore", "Edit: Insert Line Above"),
    (
        "editor.action.addSelectionToNextFindMatch",
        "Edit: Add Selection to Next Find Match",
    ),
    (
        "editor.action.selectHighlights",
        "Edit: Select All Occurrences",
    ),
    ("editor.action.insertCursorAbove", "Edit: Add Cursor Above"),
    ("editor.action.insertCursorBelow", "Edit: Add Cursor Below"),
    ("editor.action.indentLines", "Edit: Indent Line"),
    ("editor.action.outdentLines", "Edit: Outdent Line"),
    (
        "editor.action.revealDefinition",
        "Navigate: Go to Definition",
    ),
    ("editor.action.showHover", "Edit: Show Hover"),
    ("editor.action.quickFix", "Edit: Quick Fix…"),
    ("editor.fold", "View: Fold"),
    ("editor.unfold", "View: Unfold"),
    ("editor.foldAll", "View: Fold All"),
    ("editor.unfoldAll", "View: Unfold All"),
    ("editor.action.marker.next", "Navigate: Next Problem"),
    ("editor.action.marker.prev", "Navigate: Previous Problem"),
    ("undo", "Edit: Undo"),
    ("redo", "Edit: Redo"),
    ("editor.action.selectAll", "Edit: Select All"),
];

/// The palette's name for what a VS Code command id does.
fn command_name(id: &str) -> Option<&'static str> {
    MAP.iter()
        .find(|(known, _)| *known == id)
        .map(|(_, name)| *name)
}

/// VS Code's keybindings, as keys by command name, and how many were left: a binding that
/// only applies under a `when` condition, a chord of two keys, or a command Cellix hasn't.
pub fn convert_keybindings(text: &str) -> (HashMap<String, Vec<String>>, usize) {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&strip_comments(text)) else {
        return (HashMap::new(), 0);
    };
    let mut keys: HashMap<String, Vec<String>> = HashMap::new();
    let mut left = 0;
    for entry in &entries {
        let (Some(key), Some(command)) = (
            entry.get("key").and_then(Value::as_str),
            entry.get("command").and_then(Value::as_str),
        ) else {
            continue;
        };
        // `-command` removes a default binding, which Cellix's own keys for it replace.
        if command.starts_with('-') {
            continue;
        }
        let Some(name) = command_name(command) else {
            left += 1;
            continue;
        };
        let single = !key.contains(' ') && crate::keys::parse(key).is_some();
        if entry.get("when").is_some() || !single {
            left += 1;
            continue;
        }
        let shown = crate::keys::name(crate::keys::parse(key).expect("parsed above"));
        let bound = keys.entry(name.to_string()).or_default();
        if !bound.contains(&shown) {
            bound.push(shown);
        }
    }
    (keys, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_trailing_commas_are_read_through() {
        let text = r#"{
            // a line comment
            "editor.wordWrap": "on", /* inline */
            "editor.minimap.enabled": false,
            "note": "http://not.a/comment",
        }"#;
        let (settings, _) = convert_settings(text);
        assert_eq!(settings["word_wrap"], Value::Bool(true));
        assert_eq!(settings["minimap"], Value::Bool(false));
    }

    #[test]
    fn settings_cellix_has_no_equal_for_are_counted_not_guessed() {
        let (settings, left) = convert_settings(
            r#"{"editor.fontSize": 14, "files.autoSave": "afterDelay", "editor.cursorBlinking": "solid"}"#,
        );
        assert_eq!(left, 1, "the font size has no equal");
        assert_eq!(settings["auto_save"], Value::String("after_delay".into()));
        assert_eq!(settings["cursor_blink"], Value::Bool(false));
    }

    #[test]
    fn keybindings_map_to_the_commands_that_do_the_same_and_skip_the_rest() {
        let (keys, left) = convert_keybindings(
            r#"[
                {"key": "ctrl+shift+o", "command": "workbench.action.gotoSymbol"},
                {"key": "cmd+k cmd+s", "command": "workbench.action.openSettings"},
                {"key": "ctrl+b", "command": "workbench.action.toggleSidebarVisibility", "when": "editorFocus"},
                {"key": "ctrl+e", "command": "some.extension.command"},
                {"key": "ctrl+p", "command": "-workbench.action.quickOpen"}
            ]"#,
        );
        assert_eq!(
            keys["Navigate: Go to Symbol in Editor"],
            vec!["Ctrl+Shift+O".to_string()]
        );
        assert_eq!(keys.len(), 1, "{keys:?}");
        assert_eq!(left, 3, "a chord, a `when` and an unknown command");
    }

    #[test]
    fn every_mapped_command_is_a_real_palette_command() {
        let known = crate::commands::COMMANDS
            .iter()
            .map(|(name, _)| *name)
            .chain(crate::keys::key_only_names());
        let known: Vec<&str> = known.collect();
        for (id, name) in MAP {
            assert!(
                known.contains(name),
                "{id} names {name}, which isn't a command"
            );
        }
    }
}
