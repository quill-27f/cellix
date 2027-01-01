//! The maps beside the code of a state window's panes: asked for by the rows each has, kept
//! here as their rows come, and drawn as on frames.
use std::collections::BTreeMap;

use cellix_render::{Grid, Rect, Strip};
use cellix_wire::map::{Bar, MOST_ROWS, Map, SINCE};
use cellix_wire::state::{Action, Edited, EditedLines, ObjectId};

use super::{Out, Window, token_colour};
use crate::minimap;
use crate::state::replica::{Applied, Replica};
use crate::theme::Theme;

#[derive(Debug, Default)]
pub(super) struct Maps {
    epoch: u64,
    /// The rows asked for each file.
    asked: BTreeMap<ObjectId, u16>,
    held: BTreeMap<ObjectId, Held>,
}

#[derive(Debug, Default)]
pub(super) struct Held {
    lines: usize,
    bars: Vec<Vec<Bar>>,
    edited: Vec<EditedLines>,
}

impl Held {
    fn take(&mut self, map: Map) {
        self.lines = map.lines as usize;
        self.bars
            .resize(usize::from(map.rows.min(MOST_ROWS)), Vec::new());
        for (row, bars) in map.changed {
            if let Some(held) = self.bars.get_mut(usize::from(row)) {
                *held = bars;
            }
        }
        if let Some(edited) = map.edited {
            self.edited = edited;
        }
    }

    fn draw(&self, grid: &mut Grid, track: Rect, theme: &Theme) {
        for (row, bars) in self.bars.iter().enumerate() {
            let strips = bars.iter().map(|bar| {
                let color = bar.token.map_or(theme.text.fg, |t| token_colour(theme, t));
                Strip {
                    x: bar.x,
                    y: bar.y,
                    w: bar.w,
                    color: minimap::dimmed(color, theme.text.bg),
                }
            });
            minimap::draw_bars(grid, track, row, strips.collect());
        }
        let filled = minimap::filled(track, self.lines.max(1));
        for run in &self.edited {
            let how = match run.how {
                Edited::Added => crate::margin::Edited::Added,
                Edited::Modified => crate::margin::Edited::Modified,
                Edited::DeletedAbove => crate::margin::Edited::DeletedAbove,
                Edited::Unknown => continue,
            };
            let lines = (run.first as usize, run.lines as usize, self.lines);
            minimap::draw_edited(grid, track, lines, how, (filled, theme));
        }
    }
}

impl Window {
    pub(super) fn take_maps(&mut self, applied: &Applied) {
        for map in &applied.maps {
            if self.maps.asked.get(&map.id) == Some(&map.rows) {
                self.maps.held.entry(map.id).or_default().take(map.clone());
            }
        }
    }

    /// Asks for the map of each file with one on the screen, as tall as its tallest pane, and
    /// lets go of the others.
    pub(super) fn watch_maps(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            return Vec::new();
        }
        if self.maps.epoch != replica.epoch {
            self.maps = Maps {
                epoch: replica.epoch,
                ..Default::default()
            };
        }
        let mut want = BTreeMap::<ObjectId, u16>::new();
        if self.over().is_none() {
            for (i, pane) in self.panes.iter().enumerate() {
                if let (Some(id), Some(track)) = (pane.doc, pane.map_track())
                    && !self.on_page(i)
                    && replica.doc(id).is_some()
                {
                    let rows = want.entry(id).or_default();
                    *rows = (*rows).max(track.h.min(MOST_ROWS));
                }
            }
        }
        let open = |id: &ObjectId| replica.shell.tabs.iter().any(|tab| tab.id == *id);
        let gone: Vec<ObjectId> = (self.maps.asked.keys())
            .filter(|id| !want.contains_key(id))
            .copied()
            .collect();
        let mut out = Vec::new();
        for id in gone {
            self.maps.asked.remove(&id);
            self.maps.held.remove(&id);
            if open(&id) {
                out.extend(self.act_on(replica, id, Action::Map(0)));
            }
        }
        for (id, rows) in want {
            if rows > 0 && self.maps.asked.get(&id) != Some(&rows) {
                self.maps.asked.insert(id, rows);
                // The bars of another height stand elsewhere.
                self.maps.held.remove(&id);
                out.extend(self.act_on(replica, id, Action::Map(rows)));
            }
        }
        out
    }

    /// Draws pane `i`'s map, its marker as the pane stands now whether or not its bars came.
    pub(super) fn draw_map(&self, i: usize, lines: u32, grid: &mut Grid, theme: &Theme) {
        let pane = &self.panes[i];
        let (Some(id), Some(track)) = (pane.doc, pane.map_track()) else {
            return;
        };
        let side = Rect::new(
            track.x - minimap::AIR,
            track.y,
            track.w + minimap::AIR,
            track.h,
        );
        grid.fill(side, theme.text);
        let view = (
            lines.max(1) as usize,
            pane.view().top as usize,
            usize::from(track.h),
        );
        minimap::draw_view(grid, track, view, theme);
        if let Some(held) = self.maps.held.get(&id) {
            held.draw(grid, track, theme);
        }
    }
}
