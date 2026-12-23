use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Theme {
    #[default]
    Auto,
    Dark,
    Light,
}

impl Theme {
    pub fn argument(self) -> String {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
        .into()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Kind {
    #[default]
    Local,
    Ssh,
    Vitrine,
    RemoteCommand,
    Custom,
    Shell,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Bookmark {
    pub name: String,
    pub space: String,
    pub kind: Kind,
    pub directory: String,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive: Option<u8>,
}

/// A saved transport is independent of the folders opened over it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Machine {
    pub kind: Kind,
    pub host: String,
    pub name: String,
}

impl Machine {
    pub fn from_draft(mut b: Bookmark) -> Result<Self, String> {
        if !matches!(b.kind, Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand) {
            return Err("Choose a remote machine.".into());
        }
        if b.name.trim().is_empty() {
            b.name = b.host.clone();
        }
        b.directory = "~".into();
        b.validate()?;
        Ok(Self {
            kind: b.kind,
            host: b.host,
            name: b.name,
        })
    }

    pub fn entry(&self, space: &str) -> Bookmark {
        Bookmark {
            kind: self.kind,
            host: self.host.clone(),
            name: self.name.clone(),
            space: space.into(),
            directory: "~".into(),
            keepalive: None,
        }
    }
}

pub fn cli(current: Option<&Path>) -> PathBuf {
    let name = if cfg!(windows) {
        "cellix.exe"
    } else {
        "cellix"
    };
    current
        .map(|p| p.with_file_name(name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| name.into())
}

impl Bookmark {
    pub fn keepalive_seconds(&self) -> u8 {
        self.keepalive.unwrap_or(15).clamp(5, 60)
    }

    pub fn machine_key(&self) -> (u8, String) {
        match self.kind {
            Kind::Local | Kind::Shell => (0, "Local".into()),
            _ => (self.kind as u8, self.host.clone()),
        }
    }

    pub fn destination(&self) -> &str {
        match self.kind {
            Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand | Kind::Custom => &self.host,
            Kind::Shell => "Terminal",
            Kind::Local => "Local",
        }
    }

    pub fn validate(&mut self) -> Result<(), String> {
        self.name = self.name.trim().to_owned();
        self.space = self.space.trim().to_owned();
        self.host = self.host.trim().to_owned();
        if self.space.is_empty() || self.name.is_empty() {
            return Err("Enter a name.".into());
        }
        if [&self.name, &self.directory, &self.space, &self.host]
            .iter()
            .any(|s| s.chars().any(char::is_control))
        {
            return Err("Remove control characters.".into());
        }
        match self.kind {
            Kind::Local | Kind::Shell => {
                self.host.clear();
                let path = Path::new(&self.directory);
                if !path.is_absolute() || !path.is_dir() {
                    return Err("Choose an existing absolute folder.".into());
                }
                self.directory = path
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| "Choose a folder with a Unicode path.")?;
            }
            Kind::Ssh => {
                if self.host.is_empty()
                    || self.host.starts_with('-')
                    || !self
                        .host
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.-:@+[]".contains(&c))
                {
                    return Err("Use an SSH host or config alias without options.".into());
                }
                if self.directory.trim().is_empty() {
                    return Err("Enter a remote folder.".into());
                }
            }
            Kind::Vitrine => {
                if self.host.is_empty() || self.host.starts_with('-') {
                    return Err("Enter a Vitrine machine name or .utm path.".into());
                }
                // An empty Vitrine folder selects a login terminal on this
                // machine. A folder selects a managed Cellix workspace.
                if self.directory.trim().is_empty() {
                    self.directory.clear();
                }
            }
            Kind::Custom | Kind::RemoteCommand => {
                if self.kind == Kind::Custom {
                    self.directory.clear();
                } else if self.directory.trim().is_empty() {
                    return Err("Enter a remote folder.".into());
                }
                let program = Path::new(&self.host);
                if !program.is_absolute() || !program.is_file() {
                    return Err("Choose an executable by absolute path.".into());
                }
            }
        }
        Ok(())
    }

    pub fn matches(&self, query: &str) -> bool {
        [&self.name, &self.space, self.destination(), &self.directory]
            .iter()
            .any(|v| v.to_lowercase().contains(&query.to_lowercase()))
    }

    /// A login terminal: a machine's shell, with no folder behind it. A machine can have
    /// several, told apart by their names (Terminal, Terminal 2).
    pub fn is_terminal(&self) -> bool {
        self.kind == Kind::Shell || (self.kind != Kind::Local && self.directory.is_empty())
    }

    pub fn same_target(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.host == other.host
            && self.directory == other.directory
            && (!self.is_terminal() || self.name == other.name)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub font: cellix_render::CodeFont,
    pub interface_size: u16,
    pub rows_tall: f32,
    pub motion: bool,
    pub smooth: bool,
    pub cursor_blink: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            font: Default::default(),
            interface_size: 100,
            rows_tall: 1.4,
            motion: true,
            smooth: true,
            cursor_blink: true,
        }
    }
}

impl Appearance {
    /// Desktop's original virtual terminal is 8 by 18 points at 15.
    pub fn terminal_size(&self) -> f32 {
        15. * self.font.scale(self.interface_size)
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    #[serde(default = "notify_default")]
    pub notify: bool,
    #[serde(default)]
    pub disable_updates: bool,
    /// Older libraries and new profiles both draw workspaces directly.
    pub terminal_workspaces: bool,
    pub spaces: Vec<String>,
    pub bookmarks: Vec<Bookmark>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<Machine>,
    // Omit removed folders from passive CLI discovery without keeping another
    // copy of the user's project names and paths in the desktop profile.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub hidden_local: std::collections::BTreeSet<String>,
    pub theme: Theme,
    pub appearance: Appearance,
    pub keyboard: cellix_wire::Keyboard,
    #[serde(skip)]
    pub vscode_folder: Option<std::path::PathBuf>,
    #[serde(rename = "font", skip_serializing)]
    pub legacy_font: Option<f32>,
    pub restore: bool,
    // The last quit chose Keep Running: reopen those workspaces, attached.
    pub kept: bool,
    pub tabs: Vec<(Bookmark, Option<String>)>,
    pub selected: usize,
    pub split: Option<[usize; 2]>,
    pub divider: Option<f32>,
    pub sidebar_hidden: bool,
}

fn notify_default() -> bool {
    true
}

impl Library {
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut data: Self = match std::fs::read(path) {
            Ok(raw) => serde_json::from_slice(&raw)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self {
                notify: true,
                ..Self::default()
            },
            Err(e) => return Err(e),
        };
        if data.spaces.is_empty() {
            data.spaces.push("Personal".into());
        }
        for entry in &mut data.bookmarks {
            if entry.kind == Kind::Vitrine && entry.directory.trim().is_empty() {
                entry.directory = "~".into();
            }
        }
        // The current OS decides the modifier, including on a plain load
        // while a second Desktop window is saving its own preferences.
        data.keyboard.mac = cfg!(target_os = "macos");
        data.appearance.font.points = data.appearance.font.points.clamp(10, 32);
        data.appearance.interface_size = data.appearance.interface_size.clamp(80, 200);
        Ok(data)
    }

    /// One local import. A server's HOME is never consulted, even for an
    /// SSH workspace restored before the first window opens.
    pub fn open(path: &Path, home: Option<&Path>) -> io::Result<Self> {
        let mut library = Self::load(path)?;
        let saved = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .unwrap_or_default();
        library.vscode_folder = home.and_then(cellix_components::vscode_import::find);
        if saved.get("keyboard").is_none() {
            let local: cellix_wire::Keyboard = home
                .and_then(|h| std::fs::read(h.join(".config/cellix/settings.json")).ok())
                .and_then(|raw| serde_json::from_slice(&raw).ok())
                .unwrap_or_default();
            library.keyboard.keybindings = local.keybindings;
            library.keyboard.vscode_imported = local.vscode_imported;
            library.keyboard.keymap = local.keymap;
        }
        library.keyboard.vscode_found = library.vscode_folder.is_some();
        if saved.get("appearance").is_some() {
            if saved.get("keyboard").is_none() {
                library.save(path)?;
            }
            return Ok(library);
        }
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Local {
            theme: Option<String>,
            font_family: Option<String>,
            font_size: Option<u16>,
            interface_size: Option<u16>,
            interface_base: Option<u16>,
            row_height: Option<String>,
            smooth_scroll: Option<bool>,
            cursor_blink: Option<bool>,
            motion: Option<bool>,
        }
        let local: Local = home
            .and_then(|h| std::fs::read(h.join(".config/cellix/settings.json")).ok())
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        library.theme = match local.theme.as_deref() {
            Some("dark") => Theme::Dark,
            Some("light") => Theme::Light,
            Some("auto") => Theme::Auto,
            _ => library.theme,
        };
        let old = library
            .legacy_font
            .take()
            .filter(|n| *n != 15.)
            .map(|n| n.round() as u16);
        library.appearance = Appearance {
            font: cellix_render::CodeFont::new(
                local.font_family.as_deref(),
                local.font_size.or(old),
            ),
            interface_size: match local.interface_size {
                None => 100,
                Some(n) if local.interface_base.is_none() => {
                    cellix_render::typeface::from_legacy_percent(n)
                }
                Some(n) => n.clamp(80, 200),
            },
            rows_tall: match local.row_height.as_deref() {
                Some("terminal") => 1.,
                Some("comfortable") => 1.2,
                _ => 1.4,
            },
            motion: local.motion.unwrap_or(true),
            smooth: local.smooth_scroll.unwrap_or(true),
            cursor_blink: local.cursor_blink.unwrap_or(true),
        };
        library.save(path)?;
        Ok(library)
    }

    pub fn machine_index(&self, b: &Bookmark) -> Option<usize> {
        self.machines
            .iter()
            .position(|m| m.kind == b.kind && m.host == b.host)
    }

    pub fn machine_label<'a>(&'a self, b: &'a Bookmark) -> &'a str {
        self.machine_index(b)
            .map_or_else(|| b.destination(), |i| self.machines[i].name.as_str())
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&serde_json::to_vec_pretty(self)?)?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }

    fn folder_key(path: &str) -> String {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(path.as_bytes()))
    }

    pub fn hidden_local(&self, path: &str) -> bool {
        !self.hidden_local.is_empty() && self.hidden_local.contains(&Self::folder_key(path))
    }

    pub fn forget(&mut self, entry: &Bookmark) {
        self.bookmarks.retain(|b| !b.same_target(entry));
        if entry.kind == Kind::Local {
            self.hidden_local.insert(Self::folder_key(&entry.directory));
        }
        // Keep the remaining launcher's restore selection and split stable.
        if let Some(i) = self.tabs.iter().position(|(b, _)| b.same_target(entry)) {
            self.tabs.remove(i);
            let shift = |n: usize| n.saturating_sub(usize::from(n > i));
            self.selected = shift(self.selected).min(self.tabs.len().saturating_sub(1));
            self.split = self
                .split
                .filter(|pair| !pair.contains(&i))
                .map(|pair| pair.map(shift));
            if self.split.is_none() {
                self.divider = None;
            }
        }
    }

    pub fn remember(&mut self, entry: Bookmark, editing: Option<usize>) -> Result<(), String> {
        if self
            .bookmarks
            .iter()
            .enumerate()
            .any(|(i, b)| Some(i) != editing && b.same_target(&entry))
        {
            return Err("This destination is already bookmarked.".into());
        }
        if entry.kind == Kind::Local {
            self.hidden_local
                .remove(&Self::folder_key(&entry.directory));
        }
        if !self.spaces.contains(&entry.space) {
            self.spaces.push(entry.space.clone());
        }
        if let Some(i) = editing {
            self.bookmarks[i] = entry;
        } else {
            self.bookmarks.push(entry);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_options_and_control_characters() {
        let mut p = Bookmark {
            kind: Kind::Ssh,
            name: "Lab".into(),
            space: "Research".into(),
            directory: "~/a b".into(),
            ..Default::default()
        };
        for bad in ["-V", "a\nb", "u@x -p 22", "x;echo"] {
            p.host = bad.into();
            assert!(p.validate().is_err());
        }
        p.host = "dev@lab".into();
        p.validate().unwrap();
        assert!(p.matches("LAB") && p.matches("research") && p.matches("a b"));
    }
    #[test]
    fn round_trip_and_duplicate_prevention() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profiles.json");
        let mut data = Library::load(&path).unwrap();
        let mut b = Bookmark {
            name: "One".into(),
            space: "Test".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        };
        b.validate().unwrap();
        data.remember(b.clone(), None).unwrap();
        b.name = "Two".into();
        assert!(data.remember(b.clone(), None).is_err());
        data.remember(b.clone(), Some(0)).unwrap();
        data.tabs.push((b, Some("a".repeat(32))));
        data.save(&path).unwrap();
        assert!(data == Library::load(&path).unwrap());
        std::fs::write(&path, b"{").unwrap();
        assert!(Library::load(&path).is_err());
    }
    #[test]
    fn prefer_packaged_cli() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("desktop");
        let fallback = cli(None);
        assert_eq!(cli(Some(&binary)), fallback);
        let sibling = dir.path().join(fallback);
        std::fs::write(&sibling, []).unwrap();
        assert_eq!(cli(Some(&binary)), sibling);
    }
}

#[test]
fn desktop_imports_appearance_once_from_the_local_machine() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".config/cellix/settings.json");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old,r#"{"theme":"light","font_family":"Menlo","font_size":18,"interface_size":110,"motion":false,"smooth_scroll":false,"row_height":"comfortable"}"#).unwrap();
    let path = home.path().join("desktop.json");
    let load = || Library::open(&path, Some(home.path())).unwrap();
    let lib = load();
    assert_eq!(lib.theme, Theme::Light);
    assert_eq!(lib.appearance.font.family, "Menlo");
    assert_eq!(lib.appearance.font.points, 18);
    assert_eq!(lib.appearance.interface_size, 100);
    assert_eq!(lib.appearance.rows_tall, 1.2);
    assert!(!lib.appearance.motion && !lib.appearance.smooth);
    std::fs::write(old, "{}").unwrap();
    assert!(lib == load());
}

#[test]
fn desktop_migrates_local_keys_once_even_after_appearance_was_imported() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".config/cellix/settings.json");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(
        &old,
        r#"{"keybindings":{"Edit: Copy":["Cmd+K"]},"keymap":"vim","vscode_imported":true}"#,
    )
    .unwrap();
    let profile = home.path().join("desktop.json");
    std::fs::write(&profile, r#"{"appearance":{"interface_size":125}}"#).unwrap();
    let load = || Library::open(&profile, Some(home.path())).unwrap();
    let lib = load();
    assert_eq!(lib.keyboard.keymap.as_deref(), Some("vim"));
    assert_eq!(lib.keyboard.keybindings["Edit: Copy"], ["Cmd+K"]);
    assert_eq!(lib.keyboard.vscode_imported, Some(true));
    assert_eq!(lib.appearance.interface_size, 125);
    std::fs::write(&old, "{}").unwrap();
    assert_eq!(load().keyboard, lib.keyboard);
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../crates/test_env.rs"]
mod test_env;
