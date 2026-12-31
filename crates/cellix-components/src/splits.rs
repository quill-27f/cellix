//! Side pane partitions. Each cut divides an existing rectangle and appends its new half. Both
//! routes' panes are cut by these: tabs go by a name of their owner's, a key.
use crate::menu::{Choice, Item};
use crate::settings_page::Miniature;
use cellix_input::Command;
use cellix_render::Rect;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many cuts a pane takes: four groups.
pub const MOST: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub parent: usize,
    pub right: bool,
    pub percent: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Splits {
    pub layout: usize,
    #[serde(skip)]
    pub initial: Option<usize>,
    pub agents_view: bool,
    pub cuts: Vec<Cut>,
    pub tabs: BTreeMap<String, usize>,
    pub front: BTreeMap<usize, String>,
    pub zoom: bool,
    /// The group a tab that's about to start goes in.
    #[serde(skip)]
    pub target: Option<usize>,
}

pub fn drop_label(side: Option<bool>) -> &'static str {
    match side {
        Some(true) => "Split Right",
        Some(false) => "Split Down",
        None => "Move to Split",
    }
}

impl Splits {
    pub fn group(&self, tab: &str) -> usize {
        self.tabs.get(tab).copied().unwrap_or(0)
    }

    /// The tab called `old` is called `new` from here.
    pub fn replace(&mut self, old: &str, new: String) {
        if let Some(g) = self.tabs.remove(old) {
            if self.front.get(&g).is_some_and(|front| front == old) {
                self.front.insert(g, new.clone());
            }
            self.tabs.insert(new, g);
        }
    }

    /// A chosen layout owns its empty slots. A split made by dragging a tab
    /// in the single-strip view lasts only as long as that tab group does.
    pub fn keeps_slots(&self) -> bool {
        self.layout != 0 && !self.cuts.is_empty()
    }

    pub fn remove(&mut self, tab: &str) {
        if let Some(g) = self.tabs.remove(tab) {
            if self.front.get(&g).is_some_and(|front| front == tab) {
                self.front.remove(&g);
            }
            if !self.keeps_slots() {
                self.collapse(g);
            } else if !self.tabs.values().any(|v| *v == g) {
                self.zoom = false;
            }
        }
    }

    fn collapse(&mut self, g: usize) {
        if self.cuts.is_empty() || self.tabs.values().any(|v| *v == g) {
            return;
        }
        // Promote the sibling, retaining any cuts made within it.
        let child = self
            .cuts
            .iter()
            .rposition(|c| c.parent == g)
            .map_or(g, |i| i + 1);
        if child == 0 || child > self.cuts.len() {
            return;
        }
        let parent = self.cuts.remove(child - 1).parent;
        let map = |i: usize| {
            if i == child {
                parent
            } else {
                i - usize::from(i > child)
            }
        };
        for cut in &mut self.cuts {
            cut.parent = map(cut.parent)
        }
        for v in self.tabs.values_mut() {
            *v = map(*v)
        }
        self.front.remove(&g);
        self.front = std::mem::take(&mut self.front)
            .into_iter()
            .map(|(i, k)| (map(i), k))
            .collect();
        self.target = None;
        self.zoom = false;
    }

    /// `stacked` lays every cut down, in halves, for a width too narrow for panes side by
    /// side: the groups keep their numbers, and stand one above another. The groups' areas,
    /// then what each cut divides; the whole area alone where there's no room for them.
    pub fn rectangles(&self, area: Rect, stacked: bool) -> (Vec<Rect>, Vec<Rect>) {
        let mut cells = vec![area];
        let mut lines = vec![];
        for c in self.cuts.iter().take(MOST) {
            let Some(a) = cells.get_mut(c.parent) else {
                break;
            };
            let whole = *a;
            let right = c.right && !stacked;
            let span = if right { a.w } else { a.h };
            let min = if right { 12 } else { 4 };
            if span < 2 * min + 1 {
                return (vec![area], vec![]);
            }
            let percent = if stacked { 50 } else { c.percent };
            let n = ((span as u32 * percent as u32 / 100) as u16).clamp(min, span - min - 1);
            let mut b = whole;
            if right {
                a.w = n;
                b.x += n + 1;
                b.w -= n + 1;
            } else {
                a.h = n;
                b.y += n + 1;
                b.h -= n + 1;
            }
            lines.push(whole);
            cells.push(b);
        }
        (cells, lines)
    }

    /// The splits with only the tabs there are now, `tabs`, each in a group, and the `active`
    /// one in front of its own.
    pub fn now(&self, tabs: &[String], active: Option<&str>) -> Self {
        let mut s = self.clone();
        if s.cuts.is_empty() {
            s.tabs.clear();
            s.front.clear();
            return s;
        }
        s.tabs.retain(|k, _| tabs.contains(k));
        s.front.retain(|_, k| tabs.contains(k));
        for tab in tabs {
            s.tabs.entry(tab.clone()).or_default();
        }
        if let Some(active) = active {
            s.front.insert(s.group(active), active.to_string());
        }
        s
    }

    /// Puts `tab`, one of `tabs`, in group `g`, or in a new one cut from it at its right or
    /// under it. False, changing nothing, where there's no such group or no room for another.
    pub fn place(&mut self, tab: &str, g: usize, side: Option<bool>, tabs: &[String]) -> bool {
        if g > self.cuts.len() || (side.is_some() && self.cuts.len() >= MOST) {
            return false;
        }
        let old = self.group(tab);
        for tab in tabs {
            self.tabs.entry(tab.clone()).or_default();
        }
        let dest = if let Some(right) = side {
            self.cuts.push(Cut {
                parent: g,
                right,
                percent: 50,
            });
            self.cuts.len()
        } else {
            g
        };
        if old == g && side.is_some() && self.tabs.values().filter(|v| **v == old).count() == 1 {
            // Keep a sole session running in place and offer the empty half for a new tab.
            self.target = Some(dest);
        } else {
            self.tabs.insert(tab.to_string(), dest);
            self.front.insert(dest, tab.to_string());
            self.collapse(old);
        }
        self.zoom = false;
        true
    }

    /// Deals `tabs` out to the groups of a layout just chosen, in order, the rest in its last;
    /// the agents' grid fills its top row first.
    pub fn deal(&mut self, tabs: &[String]) {
        for (n, tab) in tabs.iter().enumerate() {
            let g = if self.agents_view && self.cuts.len() == 3 {
                [0, 2, 1, 3][n.min(3)]
            } else {
                n.min(self.cuts.len())
            };
            self.tabs.insert(tab.clone(), g);
            self.front.entry(g).or_insert_with(|| tab.clone());
        }
    }
}

/// The miniature of a layout cut as `cuts`, beside the file unless it's the agents' own.
pub fn miniature(cuts: Vec<Cut>, agents: bool) -> Miniature {
    let pane = if agents {
        Rect::new(0, 0, 100, 100)
    } else {
        Rect::new(65, 0, 35, 100)
    };
    let (panes, _) = Splits {
        cuts,
        ..Default::default()
    }
    .rectangles(pane, false);
    Miniature {
        panes,
        file: (!agents).then_some(Rect::new(0, 0, 64, 100)),
    }
}

pub fn builtin_cuts(i: usize) -> Vec<Cut> {
    let cut = |parent, right| Cut {
        parent,
        right,
        percent: 50,
    };
    match i {
        1 => vec![cut(0, false)],
        2 => vec![cut(0, false), cut(0, true), cut(1, true)],
        _ => vec![],
    }
}

pub const BUILTINS: [&str; 3] = ["Code and agent", "Code and agents", "Agents"];

/// Whether `cuts` can be cut: each divides a group there is by then, and there are no more than
/// a pane takes. A file on disk, or another program's words, may say anything.
pub fn sound(cuts: &[Cut]) -> bool {
    cuts.len() <= MOST && cuts.iter().enumerate().all(|(i, c)| c.parent <= i)
}

/// A layout as its menu lists it.
#[derive(Clone, Debug)]
pub struct Listed {
    /// Its number: `BUILTINS` first, then the person's own.
    pub index: usize,
    pub name: String,
    pub cuts: Vec<Cut>,
    /// The agents' own page.
    pub agents: bool,
    pub detail: Option<String>,
}

pub fn builtins() -> impl Iterator<Item = Listed> {
    BUILTINS.iter().enumerate().map(|(index, name)| Listed {
        index,
        name: (*name).to_string(),
        cuts: builtin_cuts(index),
        agents: index == 2,
        detail: match index {
            1 => Some("2 splits".to_owned()),
            2 => Some("the grid, as herdr".to_owned()),
            _ => None,
        },
    })
}

/// What the menu says of a layout that starts `n` sessions.
pub fn sessions(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 session".to_owned()),
        n => Some(format!("{n} sessions")),
    }
}

/// The layout button's menu: each layout drawn small, the `current` one marked, then what saves
/// and manages them.
pub fn menu<A: Choice>(
    layouts: impl Iterator<Item = Listed>,
    current: usize,
    run: impl Fn(Command) -> A,
) -> Vec<Item<A>> {
    let mut items = vec![Item::heading("LAYOUTS")];
    let mut own = false;
    for layout in layouts {
        if layout.index >= BUILTINS.len() && !std::mem::replace(&mut own, true) {
            items.push(Item::heading("YOURS").after_rule());
        }
        let mut item = Item::new(layout.name, run(Command::Layout(layout.index)));
        let preview = miniature(layout.cuts, layout.agents);
        item.layout_preview = Some((preview, current == layout.index));
        item.detail = layout.detail.map(Into::into);
        items.push(item);
    }
    items.push(Item::new("Save Current Layout…", run(Command::SaveLayout)).after_rule());
    items.push(Item::new("Manage Layouts…", run(Command::ManageLayouts)));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// A tab split off its group and put back leaves one group again; a chosen layout keeps
    /// its empty ones.
    #[test]
    fn a_group_goes_with_its_last_tab_unless_the_layout_is_a_chosen_one() {
        let tabs = named(&["a", "b", "c"]);
        let mut s = Splits::default().now(&tabs, Some("a"));
        assert!(s.place("b", 0, Some(true), &tabs));
        assert_eq!((s.group("a"), s.group("b"), s.group("c")), (0, 1, 0));
        assert!(s.place("c", 1, Some(false), &tabs));
        assert_eq!((s.cuts.len(), s.group("c")), (2, 2));
        // The first group's only tab goes: the ones cut from it take its place.
        s.remove("a");
        assert_eq!(s.cuts.len(), 1);
        assert_eq!((s.group("b"), s.group("c")), (0, 1));
        assert!(s.place("c", 0, None, &tabs));
        assert!(s.cuts.is_empty());

        let mut chosen = Splits {
            layout: 1,
            cuts: builtin_cuts(1),
            ..Default::default()
        };
        chosen.deal(&named(&["a", "b"]));
        chosen.remove("b");
        assert_eq!(chosen.cuts.len(), 1);
    }

    /// Four groups are the most there are, and a group alone on its tab offers an empty half.
    #[test]
    fn a_pane_is_cut_no_more_than_three_times() {
        let tabs = named(&["a", "b", "c", "d", "e"]);
        let mut s = Splits::default().now(&tabs, Some("a"));
        for tab in ["b", "c", "d"] {
            assert!(s.place(tab, 0, Some(true), &tabs));
        }
        let before = s.clone();
        assert!(!s.place("e", 0, Some(false), &tabs));
        assert!(!s.place("e", 9, None, &tabs));
        assert_eq!(s, before);

        let one = named(&["a"]);
        let mut alone = Splits::default().now(&one, Some("a"));
        assert!(alone.place("a", 0, Some(false), &one));
        assert_eq!((alone.group("a"), alone.target), (0, Some(1)));
    }

    /// The agents' grid is filled along its top row first, and its panes cover the area with a
    /// line between each two; with no room for them the area stays whole.
    #[test]
    fn the_agents_grid_fills_from_its_top_row() {
        let mut grid = Splits {
            agents_view: true,
            cuts: builtin_cuts(2),
            ..Default::default()
        };
        grid.deal(&named(&["a", "b", "c", "d", "e"]));
        let area = Rect::new(10, 2, 101, 41);
        let (cells, lines) = grid.rectangles(area, false);
        assert_eq!((cells.len(), lines.len()), (4, 3));
        let of = |tab| cells[grid.group(tab)];
        assert_eq!((of("a").x, of("a").y), (10, 2));
        assert!(of("b").x > of("a").right() && of("b").y == 2);
        assert!(of("c").x == 10 && of("c").y > of("a").bottom());
        assert_eq!((of("d").right(), of("d").bottom()), (111, 43));
        assert_eq!(of("e"), of("d"));
        let small = Rect::new(0, 0, 20, 6);
        assert_eq!(grid.rectangles(small, false), (vec![small], vec![]));
    }
}
