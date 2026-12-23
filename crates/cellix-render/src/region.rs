//! Optional interaction metadata over the ordered paint list. Neither cells nor
//! the terminal's tile keys depend on these annotations.
use crate::{Bounds, Grid};
use std::hash::{Hash, Hasher};

pub const HOVER: u8 = 1;
pub const PRESSED: u8 = 2;
pub const SELECTED: u8 = 4;
pub const DISABLED: u8 = 8;
pub const FOCUSED: u8 = 16;
pub const DIRTY: u8 = 32;

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub id: u64,
    pub kind: RegionKind,
    pub bounds: Bounds,
    /// Start inclusive, end exclusive. Empty for an unpainted hit area.
    pub paint: (u32, u32),
    pub state: u8,
    pub label: Option<String>,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Quiet,
    Danger,
    Icon,
    #[cfg_attr(feature = "serde", serde(other))]
    Unknown,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RegionKind {
    Button(ButtonStyle),
    Tab {
        closable: bool,
    },
    Chip,
    Badge,
    Card,
    Panel,
    Dialog,
    Tooltip,
    Field,
    ListRow,
    StatusItem,
    Spinner,
    Menu,
    MenuItem {
        shortcut: Option<String>,
        separator_before: bool,
        checked: Option<bool>,
    },
    Toggle {
        on: bool,
    },
    ScrollArea {
        content_rows: u32,
        top: u32,
    },
    Sash {
        across: bool,
    },
    Image {
        bitmap: u64,
    },
    TextRun,
    #[cfg_attr(feature = "serde", serde(other))]
    Unknown,
}

pub fn key(value: impl Hash) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

impl Grid {
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// Drop the annotations for a client that did not ask for them.
    pub fn clear_regions(&mut self) {
        self.regions.clear();
    }

    /// Raises by `by` units the controls painted from `from` on whose tops are in `on`, as
    /// their paint is raised: a control's region is where its ink is.
    pub fn lift_regions(&mut self, from: usize, on: std::ops::Range<i32>, by: i32) {
        for region in &mut self.regions {
            if region.paint.0 as usize >= from && on.contains(&region.bounds.y) {
                region.bounds.y -= by;
            }
        }
    }

    /// Tag the run just painted. Owner keys come from the view, never from
    /// the pointer state, the current frame or the index in the paint list.
    pub fn tag_since(&mut self, from: usize, kind: RegionKind, bounds: Bounds, owner: u64) {
        self.tag(from, kind, bounds, owner, 0, None);
    }

    pub fn tag(
        &mut self,
        from: usize,
        kind: RegionKind,
        bounds: Bounds,
        owner: u64,
        state: u8,
        label: Option<&str>,
    ) {
        if from > self.paint.len() || bounds.w <= 0 || bounds.h <= 0 {
            return;
        }
        self.regions.push(Region {
            id: key((std::mem::discriminant(&kind), owner)),
            kind,
            bounds,
            paint: (from as u32, self.paint.len() as u32),
            state,
            label: label.map(str::to_owned),
        });
    }

    pub(crate) fn remap_regions(&mut self, before: &[usize]) {
        self.remap_marks(before);
        self.regions.retain_mut(|r| {
            let (start, end) = r.paint;
            let Some(&from) = before.get(start as usize) else {
                return false;
            };
            let Some(&to) = before.get(end as usize) else {
                return false;
            };
            r.paint = (from as u32, to as u32);
            start == end || from < to
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paint, Rect, Style, UNIT};
    #[test]
    fn button_and_chip_keep_their_ink_through_insertion_scroll_and_cover() {
        let mut grid = Grid::new(40, 12, Style::default());
        let style = Style::default();
        // Include the entire conservative left reach of centred text.
        grid.button(22, 1, " Done ", "Done", style.bg, style);
        grid.chip(3., 4, 5., style.bg);
        let b = grid.regions()[0].clone();
        assert_eq!(b.paint, (0, 2));
        assert_eq!(b.label.as_deref(), Some("Done"));
        let c = grid.regions()[1].clone();
        assert_eq!(c.paint, (2, 3));
        grid.insert_paint(
            0,
            Paint::Hairline {
                bounds: Bounds::cells(30., 9., 1., 1.),
                color: style.fg,
            },
        );
        assert_eq!(grid.regions()[0].paint, (1, 3));
        assert_eq!(grid.regions()[1].paint, (3, 4));
        grid.scroll_paint(Rect::new(0, 0, 30, 8), 2);
        let [moved] = grid.regions() else {
            panic!("only the chip should remain")
        };
        assert_eq!(moved.id, c.id);
        assert_eq!(moved.bounds.y, c.bounds.y - 2 * UNIT);
        assert_eq!(moved.paint, (1, 2));
        grid.nudge_since(1, 1.);
        grid.lift_since(1, 0.125);
        let Paint::Panel { bounds, .. } = grid.paint[1] else {
            panic!()
        };
        assert_eq!(bounds, grid.regions()[0].bounds);
        grid.clear_paint_in(Rect::new(0, 1, 20, 3));
        assert!(grid.regions().is_empty());
        assert_eq!(grid.paint.len(), 1);
    }
}
