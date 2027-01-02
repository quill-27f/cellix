//! What each button that is only an icon is called, said by it under the pointer, as on
//! frames (#134): the views, the foot's items, a page's tools and the Find bar's buttons. A
//! file's tab says the key that shows it.
use super::{FootItem, Hit, Replica, Window};
use crate::look::Look;
use crate::{find, tip, toolbar};
use cellix_input::Command;
use cellix_render::Grid;

impl Window {
    pub(super) fn icon_tip(&self, grid: &mut Grid, look: Look, replica: &Replica) {
        let Some((x, y)) = self.hover else { return };
        if let Some(item) = self.foot_at(x, y) {
            return self.foot_item_tip(grid, look, item);
        }
        let all = (0, grid.width());
        if let Some((words, middle, row)) = self.find_tip(x, y) {
            return tip::draw(grid, look, words, (middle, row), all);
        }
        match self.hit_cell(x, y) {
            Some((cell, Hit::View(view))) if view < tip::VIEWS.len() => {
                let middle = f32::from(cell.x) + f32::from(cell.w) / 2.0;
                // Under it in the row over the sidebar, and beside it in a column of them.
                let layout = self.layout();
                let (at, within) = match layout.tree {
                    Some(tree) if tree.x == layout.frame && cell.y == 0 => ((middle, y + 1), all),
                    _ => ((0.0, y), (cell.right(), all.1)),
                };
                tip::draw(grid, look, tip::VIEWS[view], at, within);
            }
            Some((cell, Hit::Tab(id) | Hit::Close(id))) => {
                // From where the tab starts, whichever of its columns is pointed at.
                let start = (self.hits.iter())
                    .find(|(at, hit)| *hit == Hit::Tab(id) && at.y == cell.y)
                    .map_or(cell.x, |(at, _)| at.x);
                if let Some(key) = self.chrome.key_of(id) {
                    tip::draw(grid, look, &key, (0.0, y + 1), (start, all.1));
                }
            }
            _ => {
                let row = self.page_tools_row(replica).filter(|r| r.contains(x, y));
                let button = row.and_then(|r| toolbar::hit(r, x, self.tools_bar(replica)));
                if let Some(button) = button {
                    let middle = f32::from(button.x) + f32::from(button.width) / 2.0;
                    tip::draw(grid, look, button.name, (middle, y + 1), all);
                }
            }
        }
    }

    fn foot_item_tip(&self, grid: &mut Grid, look: Look, item: FootItem) {
        let spots = self.foot_spots();
        let settings;
        let (words, spot) = match item {
            FootItem::Workspaces => (tip::WORKSPACES, spots.workspaces),
            FootItem::Compass => (tip::COMPASS, spots.compass),
            FootItem::Bell => (tip::BELL, spots.bell),
            FootItem::Settings => {
                settings = match crate::commands::keys_of(Command::OpenSettings) {
                    Some(keys) => format!("{}  {keys}", tip::SETTINGS),
                    None => tip::SETTINGS.to_string(),
                };
                (settings.as_str(), spots.settings)
            }
            FootItem::Quit => (tip::QUIT, spots.quit.map(|(_, spot)| spot)),
            // These say what they are in words, or have a tip of their own.
            FootItem::Branch
            | FootItem::Problems
            | FootItem::Machine
            | FootItem::Change
            | FootItem::Update => return,
        };
        if let Some((at, end)) = spot {
            let middle = (f32::from(at) + f32::from(end)) / 2.0;
            self.foot_tip(grid, look, words, (at, end), |wide| middle - wide / 2.0);
        }
    }

    /// The name of the Find bar's button at a cell, its middle and the row under the bar.
    fn find_tip(&self, x: u16, y: u16) -> Option<(&'static str, f32, u16)> {
        let area = self.find_area().filter(|area| area.contains(x, y))?;
        let find = &self.finding.as_ref()?.find;
        let (field, _, _, first) = find::layout(area, find.replaces());
        let [previous, next, close, toggle, one, every] = find::NAMES;
        let named = if y > area.y {
            let at = field.right() + 1;
            vec![(one, at), (every, at + find::BUTTON)]
        } else {
            let mut row = vec![
                (previous, first),
                (next, first + find::BUTTON),
                (close, first + 2 * find::BUTTON),
            ];
            if find.replaces() {
                row.push((toggle, area.x + 1));
            }
            row
        };
        let (name, at) =
            (named.into_iter()).find(|(_, at)| (*at..at + find::BUTTON).contains(&x))?;
        let middle = f32::from(at) + f32::from(find::BUTTON) / 2.0;
        Some((name, middle, area.bottom()))
    }
}
