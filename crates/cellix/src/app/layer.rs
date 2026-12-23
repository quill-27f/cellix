//! A workspace's side of the layer above every workspace (`crate::above`): what asks for it,
//! and the button at the right end of the bar at the foot, before Compass, the bell and Settings, that
//! opens it on Workspaces. The layer itself belongs to the workspaces around this one.

use super::*;
use crate::above::Tab;

impl App {
    /// Asks the workspaces around this one for the layer above them all, on `tab`: up, or put
    /// away if it's up on that tab already. Inside Claude Code's pane there are no workspaces
    /// around it and no bar with the items that open it, so there's no layer either.
    pub(crate) fn ask_above(&mut self, tab: Tab) {
        if self.view.in_pane {
            self.say(format!(
                "{} opens over Cellix's own window, not inside Claude Code's pane",
                tab.name()
            ));
            return;
        }
        if self.view.direct_desktop {
            self.desktop_page(tab);
        } else {
            self.workspace_request = Some(WorkspaceRequest::Above(tab));
        }
    }

    /// Where the button that opens Workspaces sits in the status bar, as (start, end)
    /// columns: before Compass's item, or the bell where Compass has none.
    pub(crate) fn status_workspaces(&self) -> Option<(u16, u16)> {
        if self.view.desktop || self.view.in_pane {
            return None;
        }
        if let Some(end) = self.end_items() {
            return end.workspaces.map(super::status_end::cells_of);
        }
        let next = self.status_compass().or_else(|| self.status_bell());
        let end = match next.or_else(|| self.status_settings()) {
            Some((at, _)) => at.saturating_sub(1),
            None => self.status_last(),
        };
        Some((end.saturating_sub(BELL_WIDTH), end))
    }

    /// The button itself: the four squares, the bell's size and in its kind of chip, lit while
    /// the layer shows Workspaces.
    pub(super) fn draw_status_workspaces(
        &self,
        grid: &mut Grid,
        (at, end): (u16, u16),
        y: u16,
    ) -> Bounds {
        let theme = &self.view.theme;
        let bar = theme.status;
        let hovered = self
            .view
            .hover
            .is_some_and(|h| h.1 == y && h.0 >= at && h.0 < end);
        let showing = self.view.above.get() == Some(Tab::Workspaces);
        let icon = status_icon(self.view.measure.as_ref());
        let side = icon + STATUS_PAD;
        // Where there are pixels, as the bar's items at its end are placed.
        let placed = self.end_items().and_then(|e| e.workspaces);
        let (left, right) = placed.unwrap_or_else(|| {
            let middle = at as f32 + f32::from(BELL_WIDTH) - side;
            (middle - side, middle + side)
        });
        let middle = (left + right) / 2.0;
        let (top, bottom) =
            super::status_end::item_chip(self.view.measure.as_ref(), self.one_row_foot());
        let level = y as f32 + (top + bottom) / 2.0;
        let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
        if let Some(fill) = self.status_fill(hovered, showing) {
            grid.panel(chip, 22, Some(fill), None);
        }
        let color = if hovered || showing {
            theme.text.fg
        } else {
            bar.fg
        };
        grid.glyph(at as f32, y, Icon::Workspaces, color, "⊞", bar);
        if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
            *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
        }
        chip
    }

    /// The pointer has gone where this workspace isn't drawn: nothing here stays lit.
    pub(crate) fn unpoint(&mut self) {
        if let Some(page) = &mut self.view.page {
            page.hover = None;
        }
        self.view.hover = None;
    }

    /// Only the bar at the foot, for when the layer above the workspaces covers the rest: the
    /// frame's colour everywhere else, which the layer draws over.
    pub(crate) fn draw_foot(&self, grid: &mut Grid) {
        grid.turn = self.turn();
        grid.cursor = None;
        grid.roomy = measures::roomy(self.view.measure.as_ref());
        grid.row_air = (self.view.measure.row_air() * 100.0).round() as u16;
        grid.fill(grid.area(), self.view.theme.activity);
        grid.edge = Some(self.view.theme.activity.bg);
        self.draw_status(grid);
    }

    /// This workspace's card in the layer: its name, folder and branch, its agents and what
    /// each is doing as the Agents list says it, how Compass has it, and what it last did.
    /// `index` is its place among the window's workspaces, and `here` whether the layer was
    /// opened from it.
    pub(crate) fn above_card(&self, index: usize, here: bool) -> crate::above::Card {
        crate::above::Card::open(
            crate::above::Open {
                root: self.workspace.root(),
                rows: self.agent_rows(),
                tile: self.tile_state(),
                branch: self.branch.as_deref(),
                compass: &self.compass,
                stopped: self.stopped_count(),
            },
            index,
            here,
        )
    }
}
