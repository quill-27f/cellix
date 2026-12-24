//! Settings in a state window (1.37): the page the server sent, drawn where the files stand,
//! alone on the tab row, as the frame route draws it. Where it stands on the page, a scope
//! and its filter are the window's own; a press that changes something goes to the server on
//! `SETTINGS`, and what it changed comes back in the page it sends.

use cellix_input::{Key as InputKey, KeyEvent};
use cellix_render::{Bounds, Grid, Icon, Measure, Rect};
use cellix_wire::settings::{List, ROWS_CHECKED_MINOR};
use cellix_wire::state::{Action, SETTINGS};
use cellix_wire::{Input, MouseKind};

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
        });
        part.page.take(shown);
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
        let Some(part) = &mut self.settings else {
            return false;
        };
        grid.fill(tabs_area, look.theme.tab);
        // The line under the row, between it and the page, as under the files' tabs.
        let (x, y, w) = (
            f32::from(tabs_area.x),
            f32::from(tabs_area.y) + 1.0,
            f32::from(tabs_area.w),
        );
        grid.hairline(Bounds::cells(x, y, w, 0.0), look.theme.border);
        // The page's tab, as the frame route draws it (`tabs::draw_page`).
        let tab = tabs::draw_page(grid, look, tabs_area, NAME, Icon::Settings);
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
        let values = Values::sent(&shown.values, &names);
        (part.page).draw(grid, area, &values, (hover, look.measure), look.theme);
        part.painted = LISTS.map(|list| Some(shown.revision(list)));
        self.hits.push((area, Hit::Settings));
        true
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
        let painted = part.painted;
        let press = control.press();
        let Some(list) = press.list() else {
            return self.act_on(replica, SETTINGS, Action::Settings(press));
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
