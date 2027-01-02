//! The page over the wire (1.37): a server sends what it draws from as `Shown`, and a press
//! that changes something comes back as a `Press`. A press names a setting's word by the
//! same lists the page offers, so it's taken only where the page would offer it.

use cellix_wire::settings::{Press, Preview, Shortcut as WireShortcut, Shown, Values as Owned};

use super::{
    AUTO_SAVES, CODEX_INSTALL, Control, GEMINI_INSTALL, KEYMAPS, Miniature, ROW_HEIGHTS,
    SIDE_PANES, SettingsPage, THEMES, Values,
};
use crate::keys::Shortcut;
use crate::settings::{COMPASS_SUMMARIES, DEFAULT_AGENTS};
use crate::support::Client;

/// `word` as the list has it, so the page holds the list's own.
fn known<T>(word: &str, list: &[T], name: impl Fn(&T) -> &'static str) -> Option<&'static str> {
    list.iter().map(name).find(|known| *known == word)
}

impl Control {
    /// The press this control makes.
    pub fn press(&self) -> Press {
        match self.clone() {
            Self::Scope(scope) => Press::Scope(scope),
            Self::Section(section) => Press::Section(section),
            Self::Theme(name) => Press::Theme(name.into()),
            Self::RowHeight(name) => Press::RowHeight(name.into()),
            Self::InterfaceSize(size) => Press::InterfaceSize(size),
            Self::FontFamily => Press::FontFamily,
            Self::FontSize => Press::FontSize,
            Self::DesktopSettings => Press::DesktopSettings,
            Self::SidePane(side) => Press::SidePane(side.into()),
            Self::LayoutDefault(at) => Press::LayoutDefault(at),
            Self::LayoutRename(at) => Press::LayoutRename(at),
            Self::LayoutDelete(at) => Press::LayoutDelete(at),
            Self::SmoothScroll => Press::SmoothScroll,
            Self::Motion => Press::Motion,
            Self::Minimap => Press::Minimap,
            Self::BracketPairs => Press::BracketPairs,
            Self::WordWrap => Press::WordWrap,
            Self::StickyScroll => Press::StickyScroll,
            Self::InlayHints => Press::InlayHints,
            Self::Notify => Press::Notify,
            Self::Keymap(name) => Press::Keymap(name.into()),
            Self::FormatOnSave => Press::FormatOnSave,
            Self::AutoSave(name) => Press::AutoSave(name.into()),
            Self::ReadingWidth => Press::ReadingWidth,
            Self::CursorBlink => Press::CursorBlink,
            Self::ClearFilter => Press::ClearFilter,
            Self::Shortcut(at) => Press::Shortcut(at),
            Self::ResetShortcut(at) => Press::ResetShortcut(at),
            Self::ClaudeCode => Press::ClaudeCode,
            Self::Codex => Press::Codex,
            Self::Gemini => Press::Gemini,
            Self::Kiro => Press::Kiro,
            Self::Ghostty => Press::Ghostty,
            Self::InstallServer(at) => Press::InstallServer(at),
            Self::CopyServer(at) => Press::CopyServer(at),
            Self::InstallBrowser => Press::InstallBrowser,
            Self::CopyInstall(command) => Press::CopyInstall(command.into()),
            Self::RemoteDocs => Press::RemoteDocs,
            Self::DefaultAgent(name) => Press::DefaultAgent(name.into()),
            Self::CompassSummaries(name) => Press::CompassSummaries(name.into()),
            Self::DefaultCustom(at) => Press::DefaultCustom(at),
            Self::EditAgent(at) => Press::EditAgent(at),
            Self::RemoveAgent(at) => Press::RemoveAgent(at),
            Self::AddFound(at) => Press::AddFound(at),
            Self::AddAgent => Press::AddAgent,
            Self::ToggleAgent(name) => Press::ToggleAgent(name),
        }
    }

    /// The control a press names: none for a word no list of the page's has, or a press this
    /// page doesn't know.
    pub fn from_press(press: &Press) -> Option<Self> {
        Some(match press {
            Press::Scope(scope) => Self::Scope(*scope),
            Press::Section(section) => Self::Section(*section),
            Press::Theme(name) => Self::Theme(known(name, &THEMES, |t| t.0)?),
            Press::RowHeight(name) => Self::RowHeight(known(name, &ROW_HEIGHTS, |t| t.0)?),
            Press::InterfaceSize(size) => Self::InterfaceSize(*size),
            Press::FontFamily => Self::FontFamily,
            Press::FontSize => Self::FontSize,
            Press::DesktopSettings => Self::DesktopSettings,
            Press::SidePane(side) => Self::SidePane(known(side, &SIDE_PANES, |t| t.0)?),
            Press::LayoutDefault(at) => Self::LayoutDefault(*at),
            Press::LayoutRename(at) => Self::LayoutRename(*at),
            Press::LayoutDelete(at) => Self::LayoutDelete(*at),
            Press::SmoothScroll => Self::SmoothScroll,
            Press::Motion => Self::Motion,
            Press::Minimap => Self::Minimap,
            Press::BracketPairs => Self::BracketPairs,
            Press::WordWrap => Self::WordWrap,
            Press::StickyScroll => Self::StickyScroll,
            Press::InlayHints => Self::InlayHints,
            Press::Notify => Self::Notify,
            Press::Keymap(name) => Self::Keymap(known(name, &KEYMAPS, |t| t.0)?),
            Press::FormatOnSave => Self::FormatOnSave,
            Press::AutoSave(name) => Self::AutoSave(known(name, &AUTO_SAVES, |t| t.0)?),
            Press::ReadingWidth => Self::ReadingWidth,
            Press::CursorBlink => Self::CursorBlink,
            Press::ClearFilter => Self::ClearFilter,
            Press::Shortcut(at) => Self::Shortcut(*at),
            Press::ResetShortcut(at) => Self::ResetShortcut(*at),
            Press::ClaudeCode => Self::ClaudeCode,
            Press::Codex => Self::Codex,
            Press::Gemini => Self::Gemini,
            Press::Kiro => Self::Kiro,
            Press::Ghostty => Self::Ghostty,
            Press::InstallServer(at) => Self::InstallServer(*at),
            Press::CopyServer(at) => Self::CopyServer(*at),
            Press::InstallBrowser => Self::InstallBrowser,
            Press::CopyInstall(command) => {
                Self::CopyInstall(known(command, &[CODEX_INSTALL, GEMINI_INSTALL], |c| *c)?)
            }
            Press::RemoteDocs => Self::RemoteDocs,
            Press::DefaultAgent(name) => Self::DefaultAgent(known(name, &DEFAULT_AGENTS, |t| t.0)?),
            Press::CompassSummaries(name) => {
                Self::CompassSummaries(known(name, &COMPASS_SUMMARIES, |t| t.0)?)
            }
            Press::DefaultCustom(at) => Self::DefaultCustom(*at),
            Press::EditAgent(at) => Self::EditAgent(*at),
            Press::RemoveAgent(at) => Self::RemoveAgent(*at),
            Press::AddFound(at) => Self::AddFound(*at),
            Press::AddAgent => Self::AddAgent,
            Press::ToggleAgent(name) => Self::ToggleAgent(name.clone()),
            Press::Unknown(_)
            | Press::SaveAgent { .. }
            | Press::SetAgent { .. }
            | Press::UseFont(_)
            | Press::UseFontSize(_)
            | Press::RecordKey { .. } => return None,
        })
    }
}

impl Values<'_> {
    /// The values, owned, to send.
    pub fn owned(&self) -> Owned {
        Owned {
            theme: self.theme.into(),
            row_height: self.row_height.into(),
            interface_size: self.interface_size,
            font: self.font.clone(),
            side_pane: self.side_pane.into(),
            keymap: self.keymap.into(),
            smooth_scroll: self.smooth_scroll,
            motion: self.motion,
            minimap: self.minimap,
            view: self.view,
            inlay_hints: self.inlay_hints,
            format_on_save: self.format_on_save,
            reading_width: self.reading_width,
            cursor_blink: self.cursor_blink,
            auto_save: self.auto_save.into(),
            notify: self.notify,
            default_agent: self.default_agent.into(),
            compass_summaries: self.compass_summaries.into(),
            custom_agents: self
                .custom_agents
                .iter()
                .map(|name| name.to_string())
                .collect(),
        }
    }
}

impl<'a> Values<'a> {
    /// The values a window was sent, to draw with: `names` holds `owned.custom_agents` as
    /// the page borrows them.
    pub fn sent(owned: &'a Owned, names: &'a [&'a str]) -> Self {
        Values {
            theme: &owned.theme,
            row_height: &owned.row_height,
            interface_size: owned.interface_size,
            font: owned.font.clone(),
            side_pane: &owned.side_pane,
            keymap: &owned.keymap,
            smooth_scroll: owned.smooth_scroll,
            motion: owned.motion,
            minimap: owned.minimap,
            view: owned.view,
            inlay_hints: owned.inlay_hints,
            format_on_save: owned.format_on_save,
            reading_width: owned.reading_width,
            cursor_blink: owned.cursor_blink,
            auto_save: &owned.auto_save,
            notify: owned.notify,
            default_agent: &owned.default_agent,
            compass_summaries: &owned.compass_summaries,
            custom_agents: names,
            // A state window opens no picker over its page: nothing is lit for one.
            picking: None,
        }
    }
}

impl SettingsPage {
    /// Goes where a press on a scope, a page or the filter's clear says, as every route's
    /// page does, and says whether it was one of those: the rest change something.
    pub fn navigate(&mut self, control: &Control) -> bool {
        match *control {
            Control::Scope(scope) => {
                self.scope = Some(scope);
                self.found_top = 0;
                self.focus = None;
            }
            Control::Section(section) => {
                self.scope = None;
                // With a filter typed, a page that has rows among what it found is gone to in
                // that list; one that has none is opened, and the filter let go.
                match self.first_found_in(section).filter(|_| self.filtering()) {
                    Some(first) => self.found_top = first,
                    None => {
                        self.filter.clear();
                        self.found_top = 0;
                        // A page opens at its top, however far the last one was scrolled.
                        if self.section != section {
                            self.top = 0;
                        }
                        self.section = section;
                    }
                }
                self.focus = None;
            }
            Control::ClearFilter => {
                self.scope = None;
                self.filter.clear();
                self.found_top = 0;
                self.focus = None;
            }
            _ => return false,
        }
        true
    }

    /// What a window is sent of this page, with the values it stands at. `opened` counts the
    /// times the app opened it at a place.
    pub fn shown(&self, values: Owned, opened: u64) -> Shown {
        Shown {
            values,
            found: self.found.clone(),
            desktop: self.desktop,
            browser: matches!(self.client, Client::Desktop { browser: true }),
            agents: self.agents.clone(),
            runners: (self.runners.iter())
                .map(|(name, like)| (name.clone(), like.to_string()))
                .collect(),
            missing: self.missing.clone(),
            disabled: self.disabled.clone(),
            shortcuts: (self.shortcuts.iter())
                .map(|s| WireShortcut {
                    name: s.name.into(),
                    keys: s.keys.clone(),
                    user: s.user,
                })
                .collect(),
            layouts: self.layouts.clone(),
            previews: (self.previews.iter())
                .map(|m| Preview {
                    panes: m.panes.clone(),
                    file: m.file,
                })
                .collect(),
            layout_default: self.layout_default,
            note: self.note.clone(),
            installing: (self.installing.is_some() || self.cancel_browser.is_some())
                .then(|| self.installing_what.as_ref().map(Control::press))
                .flatten(),
            failed: self.failed.clone(),
            recording: self.recording.clone(),
            opened,
            section: Some(self.section),
            scope: self.scope,
        }
    }

    /// Takes what a server sent, keeping where the window stands on the page and what its
    /// filter holds. A runner or a command it names that this page doesn't know is left out.
    pub fn take(&mut self, shown: &Shown) {
        self.found = shown.found.clone();
        self.desktop = shown.desktop;
        if shown.desktop {
            self.client = Client::Desktop {
                browser: shown.browser,
            };
        }
        self.custom_agents = shown.values.custom_agents.clone();
        self.agents = shown.agents.clone();
        self.runners = (shown.runners.iter())
            .filter_map(|(name, like)| {
                let like = known(
                    like,
                    &crate::agents::AGENTS,
                    |agent: &(&str, &'static str)| agent.1,
                )?;
                Some((name.clone(), like))
            })
            .collect();
        self.missing = shown.missing.clone();
        self.disabled = shown.disabled.clone();
        self.shortcuts = (shown.shortcuts.iter())
            .filter_map(|s| {
                let (name, command) = crate::keys::named().find(|(name, _)| *name == s.name)?;
                Some(Shortcut {
                    name,
                    command: *command,
                    keys: s.keys.clone(),
                    user: s.user,
                })
            })
            .collect();
        self.layouts = shown.layouts.clone();
        self.previews = (shown.previews.iter())
            .map(|p| Miniature {
                panes: p.panes.clone(),
                file: p.file,
            })
            .collect();
        self.layout_default = shown.layout_default;
        self.note = shown.note.clone();
        self.installing_what = shown.installing.as_ref().and_then(Control::from_press);
        // The page draws an install under way by its channel: one that never hears stands
        // for the server's while it says one runs.
        let browser = self.installing_what == Some(Control::InstallBrowser);
        self.installing =
            (self.installing_what.is_some() && !browser).then(|| std::sync::mpsc::channel().1);
        self.cancel_browser = browser.then(|| std::sync::mpsc::channel().0);
        self.failed = shown.failed.clone();
        self.recording = shown.recording.clone();
    }
}
