//! Settings in a state window (1.37): the page the server sent, drawn where the files stand,
//! alone on the tab row, as the frame route draws it. Where it stands on the page, a scope
//! and its filter are the window's own; a press that changes something goes to the server on
//! `SETTINGS`, and what it changed comes back in the page it sends.

use crate::agent_form::{AgentForm, Intent, Layout};
use cellix_input::{Command, Key as InputKey, KeyEvent};
use cellix_render::{Bounds, Grid, Icon, Measure, Rect};
use cellix_wire::settings::{AGENT_FORM_SINCE, Press, RECORDS_SINCE};
use cellix_wire::settings::{List, ROWS_CHECKED_MINOR};
use cellix_wire::state::{Action, SETTINGS};
use cellix_wire::state::{Outcome, Reply};
use cellix_wire::{Input, Key, Mods, MouseKind};

use super::{Hit, Out, Window};
use crate::look::Look;
use crate::settings_page::{Control, Found, SettingsPage, Values};
use crate::state::replica::Replica;
use crate::support::Client;
use crate::tabs;

/// What the Settings tab is called.
const NAME: &str = "Settings";

/// What a press on a row by its place says to a server from before 1.43, which can't check
/// the row is still the one drawn: what to do, rather than a button that does nothing.
pub const OLDER_SERVER: &str = "This workspace's Cellix is older than this window and can't \
     check that row: restart the workspace to change it from here";

/// The Settings page a window shows, and the place the app last opened it at.
pub struct SettingsPart {
    pub page: SettingsPage,
    opened: Option<u64>,
    /// The revision of each list a press names by place, as the page was last drawn: a press
    /// acts on the row that was painted, never on what has come since (#134).
    painted: [Option<u64>; 4],
    disabled: Vec<String>,
    /// Whether a command's keys are being pressed, by what this window last did about it: the
    /// serial it went with, which the server's own word follows.
    recording: Option<(u64, bool)>,
}

/// Where a list's revision is kept in `SettingsPart::painted`.
fn slot(list: List) -> usize {
    match list {
        List::Layouts => 0,
        List::Agents => 1,
        List::Found => 2,
        List::Servers => 3,
    }
}

const LISTS: [List; 4] = [List::Layouts, List::Agents, List::Found, List::Servers];

impl std::fmt::Debug for SettingsPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("SettingsPart"))
            .field("section", &self.page.section)
            .field("scope", &self.page.scope)
            .field("opened", &self.opened)
            .finish_non_exhaustive()
    }
}

impl Window {
    /// Takes the page the server sent, or that it went: a page opened at a place goes there,
    /// and one that only changed stays where the window has it.
    pub(super) fn take_settings(&mut self, replica: &Replica) {
        let Some(shown) = &replica.settings else {
            self.settings = None;
            return;
        };
        let part = self.settings.get_or_insert_with(|| SettingsPart {
            page: SettingsPage::new(Found::default()),
            opened: None,
            painted: [None; 4],
            disabled: Vec::new(),
            recording: None,
        });
        part.page.take(shown);
        if std::mem::take(&mut self.side.layouts.manage) {
            part.page.filter = crate::field::TextBox::new("layout");
        }
        if part.opened != Some(shown.opened) {
            part.opened = Some(shown.opened);
            if let Some(section) = shown.section {
                part.page.section = section;
            }
            part.page.scope = shown.scope;
            part.page.found_top = 0;
            part.page.focus = None;
        }
    }

    /// Where the page stands: where the panes do, all of them.
    pub fn settings_area(&self) -> Option<Rect> {
        self.settings.as_ref()?;
        let layout = self.layout();
        let (first, last) = (layout.panes.first()?, layout.panes.last()?);
        Some(Rect::new(
            first.x,
            first.y,
            last.right().saturating_sub(first.x),
            first.h,
        ))
    }

    /// Draws the Settings tab alone on the tab row and the page under it, and says where
    /// presses land. False where the page isn't open, for the files to draw.
    pub(super) fn draw_settings(
        &mut self,
        look: Look,
        replica: &Replica,
        tabs_area: Rect,
        grid: &mut Grid,
    ) -> bool {
        let (Some(area), Some(shown)) = (self.settings_area(), replica.settings.as_ref()) else {
            return false;
        };
        let hover = self.hover;
        let picking = self.choosing_font();
        grid.fill(tabs_area, look.theme.tab);
        // The line under the row, between it and the page, as under the files' tabs.
        let (x, y, w) = (
            f32::from(tabs_area.x),
            f32::from(tabs_area.y) + 1.0,
            f32::from(tabs_area.w),
        );
        grid.hairline(Bounds::cells(x, y, w, 0.0), look.theme.border);
        // Desktop has the button in its own bar.
        let row = if self.foot.framed {
            self.draw_sidebar_button(grid, look, tabs_area)
        } else {
            tabs_area
        };
        let Some(part) = &mut self.settings else {
            return false;
        };
        // The page's tab, as the frame route draws it (`tabs::draw_page`).
        let tab = tabs::draw_page(grid, look, row, NAME, Icon::Settings);
        let close = tab.right().saturating_sub(3).max(tab.x);
        let close = Rect::new(close, tab.y, tab.right() - close, 1);
        self.hits.push((close, Hit::Close(SETTINGS)));
        self.hits.push((tab, Hit::Tab(SETTINGS)));
        if !part.page.desktop {
            part.page.client = if look.measure.in_cells() {
                Client::Cell
            } else {
                Client::Pixel
            };
        }
        let names: Vec<&str> = (shown.values.custom_agents.iter())
            .map(String::as_str)
            .collect();
        let mut values = Values::sent(&shown.values, &names);
        values.picking = picking;
        (part.page).draw(grid, area, &values, (hover, look.measure), look.theme);
        part.disabled.clone_from(&shown.disabled);
        part.painted = LISTS.map(|list| Some(shown.revision(list)));
        self.hits.push((area, Hit::Settings));
        true
    }

    /// Whether the keys pressed are a command's new ones, which Settings records: from the
    /// press that asks for them, and till Esc here or the server's word that they're kept.
    pub fn recording_keys(&self, replica: &Replica) -> bool {
        (self.settings.as_ref()).is_some_and(|part| match part.recording {
            Some((serial, on)) if serial > replica.through => on,
            _ => (replica.settings.as_ref()).is_some_and(|shown| shown.recording.is_some()),
        })
    }

    /// A key pressed while a command's new ones are recorded, before anything else reads it.
    pub(super) fn record_key(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        if !self.recording_keys(replica) {
            return None;
        }
        let (key, mods) = match input {
            Input::Key { repeat: true, .. } => return Some(Vec::new()),
            Input::Key { key, mods, .. } => (*key, *mods),
            Input::Text(text) => (Key::Char(text.chars().next()?), Mods::default()),
            Input::Mouse { .. } => return None,
        };
        let out = self.act_on(
            replica,
            SETTINGS,
            Action::Settings(Press::RecordKey { key, mods }),
        );
        if let Some(part) = self.settings.as_mut().filter(|_| key == Key::Esc) {
            part.recording = Some((self.serial, false));
        }
        Some(out)
    }

    /// Input while the page is open: its keys, while the side pane hasn't the keyboard, and
    /// presses and the wheel on it and on its tab. None for what's the rest of the window's.
    pub(super) fn settings_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let area = self.settings_area()?;
        match input {
            Input::Mouse { kind, x, y, .. } => {
                let at = (x.max(0.0) as u16, y.max(0.0) as u16);
                match (self.hit(at.0, at.1), kind) {
                    (Some(Hit::Close(SETTINGS)), MouseKind::Left | MouseKind::Middle) => {
                        Some(self.close_settings(replica))
                    }
                    (Some(Hit::Tab(SETTINGS)), _) => Some(Vec::new()),
                    (Some(Hit::Settings), MouseKind::ScrollUp | MouseKind::ScrollDown) => {
                        let by = if *kind == MouseKind::ScrollUp { -1 } else { 1 };
                        let part = self.settings.as_mut()?;
                        part.page.scroll_by(by, area);
                        Some(Vec::new())
                    }
                    (Some(Hit::Settings), MouseKind::Left) => {
                        let part = self.settings.as_mut()?;
                        match part.page.control_at(area, at.0, at.1) {
                            Some(control) => Some(self.press_setting(replica, control)),
                            None => {
                                // A press in the filter puts its caret at the letter pressed.
                                part.page.press_filter(area, (*x, at.1), measure);
                                Some(Vec::new())
                            }
                        }
                    }
                    (Some(Hit::Settings), _) => Some(Vec::new()),
                    _ => None,
                }
            }
            // The side pane's, once it shows: a terminal just asked for has no room yet.
            _ if self.side.focused && self.layout().side.is_some() => None,
            Input::Key { key, mods, .. } => {
                // Ctrl and Cmd keys are the window's, so the palette opens from here; but
                // Ctrl+W closes Settings, as it closes any tab.
                if mods.ctrl || mods.cmd {
                    return matches!(key, cellix_wire::Key::Char('w' | 'W'))
                        .then(|| self.close_settings(replica));
                }
                let key = cellix_wire::key_event(*key, *mods);
                Some(self.settings_key(replica, key, area))
            }
            Input::Text(text) => {
                let mut out = Vec::new();
                for c in text.chars().filter(|c| !c.is_control()) {
                    out.extend(self.settings_key(
                        replica,
                        KeyEvent::plain(InputKey::Char(c)),
                        area,
                    ));
                }
                Some(out)
            }
        }
    }

    /// A key on the page, as the frame route's takes it: Esc lets go of the filter's words,
    /// then of a scope, then closes; the arrows and Tab step through the controls, Enter and
    /// Space press the one stepped to, and the rest edit the filter.
    fn settings_key(&mut self, replica: &Replica, key: KeyEvent, area: Rect) -> Vec<Out> {
        let Some(part) = &mut self.settings else {
            return Vec::new();
        };
        let page = &mut part.page;
        match key.key {
            InputKey::Esc if !page.filter.is_empty() => {
                page.filter.clear();
                page.found_top = 0;
            }
            InputKey::Esc if page.scope.is_some() => {
                page.scope = None;
                page.found_top = 0;
                page.focus = None;
            }
            InputKey::Esc => return self.close_settings(replica),
            InputKey::Down | InputKey::Right | InputKey::Tab => page.step(area, 1),
            InputKey::Up | InputKey::Left | InputKey::BackTab => page.step(area, -1),
            InputKey::Enter => {
                if let Some(control) = page.focused(area) {
                    return self.press_setting(replica, control);
                }
            }
            InputKey::Char(' ') if page.focus.is_some() || page.filter.is_empty() => {
                if let Some(control) = page.focused(area) {
                    return self.press_setting(replica, control);
                }
            }
            _ => {
                if page.filter.key(key) {
                    page.found_top = 0;
                }
            }
        }
        Vec::new()
    }

    /// A press on a control: where the page stands is the window's; the rest the server does.
    fn press_setting(&mut self, replica: &Replica, control: Control) -> Vec<Out> {
        let Some(part) = &mut self.settings else {
            return Vec::new();
        };
        if part.page.navigate(&control) {
            return Vec::new();
        }
        if matches!(&control, Control::FontFamily | Control::FontSize)
            && replica.minor >= cellix_wire::settings::FONTS_SINCE
        {
            let area = self.settings_area().unwrap_or_default();
            let Some(part) = &self.settings else {
                return Vec::new();
            };
            let spots = part.page.controls(area);
            let spot = spots.iter().find(|(_, c)| *c == control).map(|(at, _)| *at);
            if let (Some(spot), Some(shown)) = (spot, replica.settings.as_ref()) {
                let font = shown.values.font.clone();
                self.open_fonts(control, &font, (spot, area.bottom()));
            }
            return Vec::new();
        }
        let painted = part.painted;
        if matches!(&control, Control::AddAgent | Control::EditAgent(_)) {
            if replica.minor < AGENT_FORM_SINCE {
                self.said =
                    Some("Restart the workspace with the updated Cellix to edit agents".into());
                return Vec::new();
            }
            let Some(revision) = painted[slot(List::Agents)].filter(|r| {
                replica
                    .settings
                    .as_ref()
                    .is_some_and(|p| p.revision(List::Agents) == *r)
            }) else {
                self.said = Some(List::Agents.changed().into());
                return Vec::new();
            };
            let form = if let Control::EditAgent(i) = control {
                let Some(agent) = part.page.agents.get(i) else {
                    return Vec::new();
                };
                AgentForm::edit(i, agent)
            } else {
                AgentForm::default()
            };
            self.runner = Some(Box::new(Runner {
                form,
                revision,
                pending: None,
                disconnected: false,
            }));
            return Vec::new();
        }
        let press = match control {
            Control::ToggleAgent(key) if replica.minor >= AGENT_FORM_SINCE => Press::SetAgent {
                enabled: part.disabled.contains(&key),
                key,
            },
            other => other.press(),
        };
        let Some(list) = press.list() else {
            let records = matches!(press, Press::Shortcut(_));
            if records && replica.minor < RECORDS_SINCE {
                self.said =
                    Some("Restart the workspace with the updated Cellix to change keys".into());
                return Vec::new();
            }
            let out = self.act_on(replica, SETTINGS, Action::Settings(press));
            if let Some(part) = self.settings.as_mut().filter(|_| records) {
                part.recording = Some((self.serial, true));
            }
            return out;
        };
        // A row named by its place: only as it was painted, and only to a server that checks
        // the list hasn't changed since.
        if replica.minor < ROWS_CHECKED_MINOR {
            self.said = Some(OLDER_SERVER.into());
            return Vec::new();
        }
        let painted = painted[slot(list)];
        let now = replica.settings.as_ref().map(|shown| shown.revision(list));
        let Some(painted) = painted.filter(|painted| Some(*painted) == now) else {
            // It has changed since it was painted: nothing, and the page is drawn again.
            self.said = Some(list.changed().into());
            return Vec::new();
        };
        self.serial += 1;
        vec![self.send(SETTINGS, painted, Action::Settings(press))]
    }

    /// Puts the page away here at once, and on the server.
    pub(super) fn close_settings(&mut self, replica: &Replica) -> Vec<Out> {
        self.settings = None;
        self.act_on(replica, SETTINGS, Action::Close)
    }
}

// Runner text stays in this window until Save. The page may be refreshed
// underneath the form, but the revision the edit began on must not change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Runner {
    form: AgentForm,
    revision: u64,
    pending: Option<u64>,
    disconnected: bool,
}

impl Runner {
    pub(super) fn disconnected(mut self) -> Self {
        self.disconnected = true;
        self.form.error = Some(
            if self.pending.take().is_some() {
                "Connection lost. Check Your agents before saving again."
            } else {
                "Reconnected. Copy your draft and reopen the form."
            }
            .into(),
        );
        self
    }
}

impl Window {
    pub(super) fn editing_runner(&self) -> bool {
        self.runner.is_some()
    }

    pub(super) fn draw_runner(&self, grid: &mut Grid, measure: &dyn Measure) {
        let Some(runner) = &self.runner else { return };
        let cmd = runner.form.command.text().trim();
        // Only report commands the workspace has actually found. A remote
        // window's own PATH says nothing about the workspace machine.
        let found = !runner.disconnected
            && self.settings.as_ref().is_some_and(|part| {
                part.page.runners.iter().any(|(c, _)| c == cmd)
                    || (part.page.agents.iter().any(|a| a.command == cmd)
                        && !part.page.missing.iter().any(|c| c == cmd))
            });
        Layout {
            size: self.size,
            measure,
            theme: &self.theme,
        }
        .draw(grid, &runner.form, found, self.hover.map(|_| self.pointer));
    }

    pub(super) fn runner_command(&mut self, command: Command) -> Vec<Out> {
        let Some(runner) = self.runner.as_mut() else {
            return Vec::new();
        };
        let field = runner.form.field_mut();
        if command == Command::Copy || (command == Command::Cut && runner.pending.is_none()) {
            let text = field.selected().map(str::to_owned);
            if command == Command::Cut {
                field.delete_selection();
            }
            return text.into_iter().map(Out::Clipboard).collect();
        }
        if runner.pending.is_none() {
            field.run(command);
        }
        Vec::new()
    }

    pub(super) fn runner_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(runner) = &mut self.runner else {
            return Vec::new();
        };
        if runner.pending.is_some() {
            return Vec::new();
        }
        let intent = match input {
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => Layout {
                size: self.size,
                measure,
                theme: &self.theme,
            }
            .click(&mut runner.form, (*x, *y)),
            Input::Mouse { .. } => return Vec::new(),
            Input::Key { key, mods, repeat } => {
                let key = cellix_wire::key_event(*key, *mods);
                if *repeat && matches!(key.key, InputKey::Enter | InputKey::Esc) {
                    return Vec::new();
                }
                if let Some(command @ (Command::Copy | Command::Cut)) = self.bindings.command(key) {
                    return self.runner_command(command);
                }
                runner.form.key(key)
            }
            Input::Text(text) => {
                let line = text.split(['\r', '\n']).next().unwrap_or_default();
                if !line.is_empty() {
                    runner.form.field_mut().insert(line);
                }
                Intent::Stay
            }
        };
        match intent {
            Intent::Stay => {}
            Intent::Cancel => self.runner = None,
            Intent::Save => {
                if runner.disconnected {
                    return Vec::new();
                }
                if replica.settings.as_ref().map(|p| p.revision(List::Agents))
                    != Some(runner.revision)
                {
                    runner.form.error =
                        Some("Agents changed. Copy your edits and reopen the form.".into());
                    return Vec::new();
                }
                self.serial += 1;
                runner.pending = Some(self.serial);
                let press = Press::SaveAgent {
                    editing: runner.form.editing,
                    runner: runner.form.runner(),
                };
                let revision = runner.revision;
                return vec![self.send(SETTINGS, revision, Action::Settings(press))];
            }
        }
        Vec::new()
    }

    pub(super) fn runner_reply(&mut self, reply: &Reply) -> bool {
        let Some(runner) = &mut self.runner else {
            return false;
        };
        if runner.pending != Some(reply.serial) {
            return false;
        }
        if reply.outcome == Outcome::Done {
            self.runner = None;
        } else {
            runner.pending = None;
            runner.form.error = Some(
                reply
                    .correction
                    .clone()
                    .unwrap_or_else(|| "Could not save your agent".to_string()),
            );
        }
        true
    }
}
