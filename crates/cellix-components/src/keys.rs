//! Keyboard shortcuts: every command's keys, the ones the person set in place of the
//! defaults, and keys two commands share.

use std::collections::HashMap;
use std::sync::OnceLock;

use cellix_input::{Command, Key, KeyEvent, Mods, simple_keymap};

use crate::commands::{COMMANDS, bare, goes_by, keys_of};

/// Commands that have keys but no row in the palette, which the page lists too.
const KEYS_ONLY: [(&str, Command); 17] = [
    ("View: Show All Commands", Command::CommandPalette),
    ("Navigate: Go to File", Command::QuickOpen),
    ("Edit: Copy", Command::Copy),
    ("Edit: Cut", Command::Cut),
    ("Edit: Paste", Command::Paste),
    (
        "Edit: Add Selection to Next Find Match",
        Command::SelectNextMatch,
    ),
    ("Edit: Select All Occurrences", Command::SelectAllMatches),
    ("Edit: Add Cursor Above", Command::AddCursorAbove),
    ("Edit: Add Cursor Below", Command::AddCursorBelow),
    ("Edit: Move Line Down", Command::MoveLineDown),
    ("Edit: Delete Line", Command::DeleteLine),
    ("Edit: Insert Line Below", Command::InsertLineBelow),
    ("Edit: Insert Line Above", Command::InsertLineAbove),
    ("Navigate: Next Problem", Command::NextProblem),
    ("Navigate: Previous Problem", Command::PreviousProblem),
    ("Edit: Indent Line", Command::Indent),
    ("Edit: Outdent Line", Command::Outdent),
];

/// Commands the palette once listed and no longer does. Keys set for one in settings still
/// run it, and it's on no list. Show Agents opened or closed the side pane, as Toggle Side
/// Pane does, and read like List Agents beside it.
const DROPPED: [(&str, Command); 1] = [("Agent: Show Agents", Command::ShowAgents)];

/// The names of the commands that have keys and no place in the palette's list.
#[cfg(test)]
pub fn key_only_names() -> impl Iterator<Item = &'static str> {
    KEYS_ONLY.iter().map(|(name, _)| *name)
}

/// Every command the page lists, by name.
pub(crate) fn named() -> impl Iterator<Item = &'static (&'static str, Command)> {
    COMMANDS.iter().chain(KEYS_ONLY.iter())
}

/// A key as settings and the page write it: `Ctrl+Shift+B`, `F12`, `Alt+Up`.
pub fn name(event: KeyEvent) -> String {
    let mut parts: Vec<String> = Vec::new();
    if event.key == Key::LineStart {
        parts.push("Cmd".into());
    }
    if event.mods.ctrl {
        parts.push("Ctrl".into());
    }
    if event.mods.alt {
        parts.push("Alt".into());
    }
    if event.mods.shift {
        parts.push("Shift".into());
    }
    parts.push(match event.key {
        Key::Char(' ') => "Space".into(),
        Key::Char(c) => c.to_uppercase().to_string(),
        Key::Enter => "Enter".into(),
        Key::Tab | Key::BackTab => "Tab".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Esc => "Escape".into(),
        Key::LineStart | Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::F(n) => format!("F{n}"),
        Key::Number(n) => n.to_string(),
    });
    parts.join("+")
}

/// A key from its name, in any case: `ctrl+shift+b` as VS Code writes it works too.
pub fn parse(text: &str) -> Option<KeyEvent> {
    let mut mods = Mods::default();
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    // `Ctrl++` names the plus key.
    let (last, rest): (&str, &[&str]) = if text.ends_with("++") {
        ("+", &parts[..parts.len().saturating_sub(2)])
    } else {
        let (last, rest) = parts.split_last()?;
        (last, rest)
    };
    let mut cmd = false;
    for part in rest {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "cmd" | "meta" => cmd = true,
            "alt" | "option" | "opt" => mods.alt = true,
            "shift" => mods.shift = true,
            _ => return None,
        }
    }
    let lower = last.to_ascii_lowercase();
    let key = match lower.as_str() {
        "space" => Key::Char(' '),
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "escape" | "esc" => Key::Esc,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        f if f.starts_with('f') && f.len() > 1 => Key::F(f[1..].parse().ok()?),
        _ => {
            let mut chars = lower.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            Key::Char(c)
        }
    };
    let event = KeyEvent { key, mods };
    Some(if cmd { event.with_command() } else { event })
}

/// How a key arrives, made one form, so `Ctrl+Shift+P` matches however the terminal
/// sent it: shifted letters come as capitals, Shift+Tab as BackTab.
pub fn normal(event: KeyEvent) -> KeyEvent {
    let mut event = event;
    match event.key {
        Key::Char(c) if c.is_ascii_uppercase() => {
            event.key = Key::Char(c.to_ascii_lowercase());
            event.mods.shift = true;
        }
        Key::BackTab => {
            event.key = Key::Tab;
            event.mods.shift = true;
        }
        _ => {}
    }
    event
}

/// Keys terminals send for others, which aren't worth listing as a command's own.
const STAND_INS: [&str; 5] = ["Ctrl+4", "Ctrl+7", "Ctrl+_", "Ctrl+Shift+_", "Ctrl+~"];

/// Every command's default keys, found by asking the key map about every key, so this can't
/// drift from what the keys really do. The key the palette shows comes first.
pub fn defaults() -> &'static HashMap<Command, Vec<String>> {
    static FOUND: OnceLock<HashMap<Command, Vec<String>>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let mut found: HashMap<Command, Vec<String>> = HashMap::new();
        let mut keys: Vec<Key> = vec![
            Key::Enter,
            Key::Tab,
            Key::Backspace,
            Key::Delete,
            Key::Esc,
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
        ];
        keys.extend((1..=12).map(Key::F));
        keys.extend((1..=9).map(Key::Number));
        keys.extend(
            (' '..='~')
                .filter(|c| !c.is_ascii_uppercase())
                .map(Key::Char),
        );
        for bits in 0..8u8 {
            let mods = Mods {
                ctrl: bits & 1 != 0,
                alt: bits & 2 != 0,
                shift: bits & 4 != 0,
            };
            for key in &keys {
                let event = KeyEvent { key: *key, mods };
                let Some(command) = simple_keymap(event) else {
                    continue;
                };
                let written = name(event);
                // Ctrl+4 and Ctrl+7 stand in for other keys as characters; as a reported digit
                // each is its own key, the numbered tab's.
                if !matches!(key, Key::Number(_)) && STAND_INS.contains(&written.as_str()) {
                    continue;
                }
                // Ctrl+Shift+S saves only because Ctrl+S does: only the plainer one is listed.
                let fewer = [
                    Mods {
                        ctrl: false,
                        ..mods
                    },
                    Mods { alt: false, ..mods },
                    Mods {
                        shift: false,
                        ..mods
                    },
                ];
                let plainer = fewer.iter().filter(|m| **m != mods).any(|m| {
                    let event = KeyEvent {
                        key: *key,
                        mods: *m,
                    };
                    simple_keymap(event) == Some(command)
                });
                if plainer {
                    continue;
                }
                let list = found.entry(command).or_default();
                if !list.contains(&written) {
                    list.push(written);
                }
            }
        }
        // The key the palette shows comes first.
        for (command, keys) in &mut found {
            if let Some(main) = keys_of(*command)
                && let Some(at) = keys.iter().position(|k| k == main)
            {
                let main = keys.remove(at);
                keys.insert(0, main);
            }
        }
        found
    })
}

/// A command as the shortcuts page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub name: &'static str,
    pub command: Command,
    pub keys: Vec<String>,
    /// Set by the person, rather than Cellix's own.
    pub user: bool,
}

/// The person's keys, by the palette's name for each command, in place of its defaults. An
/// empty list takes a command's keys away. A name without its category is read too, as
/// settings written before commands had categories have it.
#[derive(Debug, Default)]
pub struct Bindings {
    /// Each key the person set, and its command.
    bound: HashMap<KeyEvent, Command>,
    /// Commands whose defaults the person replaced.
    replaced: Vec<Command>,
    primary: HashMap<Command, KeyEvent>,
}

impl Bindings {
    pub fn new(set: &HashMap<String, Vec<String>>) -> Self {
        let mut bindings = Self::default();
        // The client and server have different hash seeds. Pick a stable
        // winner if two saved entries use the same shortcut.
        let mut entries: Vec<_> = set.iter().collect();
        entries.sort_by_key(|(name, _)| *name);
        for (name, keys) in entries {
            let known = named().chain(DROPPED.iter());
            let Some((_, command)) = known.into_iter().find(|(title, _)| goes_by(title, name))
            else {
                continue;
            };
            bindings.replaced.push(*command);
            for key in keys.iter().filter_map(|k| parse(k)) {
                bindings.primary.entry(*command).or_insert(normal(key));
                bindings.bound.insert(normal(key), *command);
            }
        }
        bindings
    }

    /// A hint beside an action, omitted when another binding took its key.
    pub fn hint(&self, command: Command, default: &str, mac: bool) -> Option<String> {
        let event = if self.replaced.contains(&command) {
            self.primary(command)?
        } else {
            parse(default)?
        };
        (self.command(event) == Some(command)).then(|| label(name(event), mac))
    }

    pub fn custom(&self, event: KeyEvent) -> bool {
        self.bound.contains_key(&normal(event))
    }

    /// The client sends an action for a command's primary shortcut. Keep
    /// aliases and plain typing verbatim so prompts, shell programs and
    /// shortcut recording receive the exact key that was pressed.
    pub fn action(&self, event: KeyEvent) -> Option<&'static str> {
        if !(event.mods.ctrl || event.mods.alt || matches!(event.key, Key::F(_))) {
            return None;
        }
        let cmd = self.command(event)?;
        if self.primary(cmd)? != event {
            return None;
        }
        named().find(|(_, c)| *c == cmd).map(|(name, _)| *name)
    }

    fn primary(&self, cmd: Command) -> Option<KeyEvent> {
        if self.replaced.contains(&cmd) {
            return self.primary.get(&cmd).copied();
        }
        // Written Ctrl+2, which parses as the character; the key that shows tab 2 is the
        // digit as a terminal reports it.
        if let Command::ShowTab(n) = cmd {
            return Some(KeyEvent {
                key: Key::Number(n),
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
            });
        }
        parse(defaults().get(&cmd)?.first()?)
    }

    /// The focus may have moved while a named action was in flight. Keep
    /// its equivalent key for the contextual handlers (including a PTY).
    pub fn resolve(&self, name: &str) -> Option<(Command, KeyEvent)> {
        let (_, cmd) = named().find(|(title, _)| *title == name)?;
        Some((*cmd, self.primary(*cmd)?))
    }

    /// What a key does: the person's binding first, then the default unless replaced.
    pub fn command(&self, event: KeyEvent) -> Option<Command> {
        if let Some(command) = self.bound.get(&normal(event)) {
            return Some(*command);
        }
        // A key the person bound as Ctrl+5 is that key as a reported digit too.
        if let Key::Number(n) = event.key
            && let Some(command) = self.bound.get(&KeyEvent {
                key: Key::Char(char::from(b'0' + n)),
                mods: event.mods,
            })
        {
            return Some(*command);
        }
        let command = simple_keymap(event)?;
        // Keys that edit text aren't on the page, so they can't have been replaced.
        (!self.replaced.contains(&command)).then_some(command)
    }
}

/// The keyboard of the client decides the modifier on the label.
pub fn label(key: String, mac: bool) -> String {
    if mac && let Some(rest) = key.strip_prefix("Ctrl+") {
        let cmd = format!("Cmd+{rest}");
        if parse(&cmd) == parse(&key) {
            return cmd;
        }
    }
    key
}

/// Every command, with the keys it has now.
pub fn shortcuts(set: &HashMap<String, Vec<String>>) -> Vec<Shortcut> {
    let defaults = defaults();
    let mut list: Vec<Shortcut> = named()
        .map(
            |(name, command)| match set.get(*name).or_else(|| set.get(bare(name))) {
                Some(keys) => Shortcut {
                    name,
                    command: *command,
                    keys: keys.iter().filter_map(|k| parse(k)).map(name_of).collect(),
                    user: true,
                },
                None => Shortcut {
                    name,
                    command: *command,
                    keys: defaults.get(command).cloned().unwrap_or_default(),
                    user: false,
                },
            },
        )
        .collect();
    list.sort_by_key(|s| s.name.to_lowercase());
    list
}

fn name_of(event: KeyEvent) -> String {
    name(normal(event))
}

/// How many commands each key is on, by its name.
pub fn sharing(list: &[Shortcut]) -> HashMap<String, usize> {
    let mut count: HashMap<String, usize> = HashMap::new();
    for shortcut in list {
        for key in &shortcut.keys {
            *count.entry(key.clone()).or_default() += 1;
        }
    }
    count
}

/// Whether a row fits what's typed: by name, or by keys as `ctrl+r` or `Ctrl+R`.
pub fn matches(shortcut: &Shortcut, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    shortcut.name.to_lowercase().contains(&query)
        || shortcut
            .keys
            .iter()
            .any(|k| k.to_lowercase().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_both_ways() {
        for text in [
            "Cmd+Shift+Left",
            "Ctrl+Shift+B",
            "F12",
            "Alt+Up",
            "Ctrl+\\",
            "Ctrl+Space",
            "Shift+F8",
        ] {
            assert_eq!(name(parse(text).unwrap()), text);
        }
        assert_eq!(parse("ctrl+shift+b"), parse("Ctrl+Shift+B"));
        assert!(parse("Hyper+X").is_none());
    }

    #[test]
    fn defaults_come_from_the_key_map_itself() {
        let found = defaults();
        assert_eq!(found[&Command::CommandPalette][0], "Ctrl+Shift+P");
        assert!(found[&Command::CommandPalette].contains(&"F1".to_string()));
        assert!(found[&Command::RunBuildTask].contains(&"Ctrl+Shift+B".to_string()));
        assert_eq!(found[&Command::SplitPane], vec!["Ctrl+\\".to_string()]);
    }

    /// Ctrl+1 to 8 and Ctrl+9 are listed as the keys of View: Open Tab 1 to 8 and Open Last Tab,
    /// and the palette has all nine, each with its key.
    #[test]
    fn the_numbered_tabs_have_their_keys_and_their_palette_entries() {
        let found = defaults();
        for n in 1..=9u8 {
            assert_eq!(found[&Command::ShowTab(n)], vec![format!("Ctrl+{n}")]);
        }
        let titles: Vec<_> = crate::commands::COMMANDS
            .iter()
            .filter(|(_, c)| matches!(c, Command::ShowTab(_)))
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(titles.len(), 9);
        assert_eq!(titles[0], "View: Open Tab 1");
        assert_eq!(titles[8], "View: Open Last Tab");
        // A key the person bound as Ctrl+5 wins over the default for the digit's own key.
        let mut bindings = Bindings::default();
        bindings
            .bound
            .insert(parse("Ctrl+5").unwrap(), Command::Save);
        let five = KeyEvent {
            key: Key::Number(5),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        };
        assert_eq!(bindings.command(five), Some(Command::Save));
        assert_eq!(Bindings::default().command(five), Some(Command::ShowTab(5)));
    }

    /// Show Agents left the palette and the Keyboard page: it did what Toggle Side Pane
    /// does, and stood beside List Agents with nothing to tell them apart. Keys someone
    /// set for it in settings still run it.
    #[test]
    fn a_command_dropped_from_the_lists_keeps_the_keys_set_for_it() {
        let listed = |set: &HashMap<String, Vec<String>>| {
            let list = shortcuts(set);
            list.iter().any(|s| s.command == Command::ShowAgents)
        };
        assert!(!COMMANDS.iter().any(|(_, c)| *c == Command::ShowAgents));
        assert!(!listed(&HashMap::new()));
        // By the name it had before categories, and by its title.
        for name in ["Show Agents", "Agent: Show Agents"] {
            let mut set = HashMap::new();
            set.insert(name.to_string(), vec!["Ctrl+Alt+G".to_string()]);
            let bindings = Bindings::new(&set);
            let keys = parse("Ctrl+Alt+G").unwrap();
            assert_eq!(bindings.command(keys), Some(Command::ShowAgents), "{name}");
            assert!(!listed(&set), "and it's still on no list");
        }
        // List Agents, which it read like, is where it was.
        assert!(COMMANDS.iter().any(|(_, c)| *c == Command::ListAgents));
    }

    #[test]
    fn the_persons_keys_win_and_replace_the_defaults() {
        let mut set = HashMap::new();
        set.insert(
            "Rerun Last Task".to_string(),
            vec!["Ctrl+Alt+R".to_string()],
        );
        set.insert("Toggle Sidebar".to_string(), vec![]);
        set.insert("Open Recent…".to_string(), vec!["ctrl+r".to_string()]);
        let bindings = Bindings::new(&set);
        let ctrl_alt_r = parse("Ctrl+Alt+R").unwrap();
        assert_eq!(bindings.command(ctrl_alt_r), Some(Command::RerunLastTask));
        assert_eq!(bindings.command(KeyEvent::ctrl('b')), None, "taken away");
        assert_eq!(
            bindings.command(KeyEvent::ctrl('r')),
            Some(Command::OpenRecent)
        );
        assert_eq!(bindings.command(KeyEvent::ctrl('s')), Some(Command::Save));
        let list = shortcuts(&set);
        let shared = sharing(&list);
        assert_eq!(shared["Ctrl+R"], 2, "Replace in File keeps it too");
    }
}
