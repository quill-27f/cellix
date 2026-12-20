use cellix_render::{CellMeasure, Grid, Rect, RegionKind, Style, region};

use super::*;
use crate::look::Look;
use crate::theme::Theme;

fn tab(name: &str, front: bool, dirty: bool) -> Tab<'_> {
    Tab {
        name,
        mark: Mark::File,
        dirty,
        front,
        key: key(0, name),
    }
}

/// On cells a tab is its letters and five columns, one more between two, and those that
/// fit all show with no chip.
#[test]
fn tabs_that_fit_all_show_side_by_side() {
    let names = ["a.txt", "bb.txt"];
    let widths: Vec<u16> = (names.iter())
        .map(|n| width(&CellMeasure, &tab(n, false, false)))
        .collect();
    assert_eq!(widths, [10, 11]);
    let strip = strip(&CellMeasure, Rect::new(3, 0, 40, 1), &widths, 1, None);
    assert_eq!(strip.tabs, [(0, 3, 10), (1, 14, 11)]);
    assert_eq!((strip.before, strip.after), (None, None));
    assert_eq!(strip.at(5), Some((0, false)));
    assert_eq!(strip.at(12), Some((0, true)), "the × and a little round it");
    assert_eq!(strip.at(13), None, "the column between two");
}

/// Too many to fit: the tab in front shows whole, with a chip at each end counting those out
/// of view there, and the wheel turns the strip and keeps it turned while that tab's in
/// front.
#[test]
fn a_strip_too_long_shows_the_front_tab_and_counts_the_rest() {
    let widths = [10; 8];
    let area = Rect::new(0, 0, 40, 1);
    let at_end = strip(&CellMeasure, area, &widths, 7, None);
    assert!(at_end.tabs.iter().any(|t| t.0 == 7), "{at_end:?}");
    let (chip, before) = at_end.before.expect("a chip for those before");
    assert_eq!(chip.x, 0);
    assert_eq!(before, at_end.tabs[0].0);
    assert_eq!(at_end.after, None);
    assert_eq!(at_end.chip_at(1), Some((chip, true)));

    let at_start = strip(&CellMeasure, area, &widths, 0, None);
    assert_eq!(at_start.tabs[0], (0, 0, 10));
    let (_, after) = at_start.after.expect("a chip for those after");
    assert_eq!(after, 8 - at_start.tabs.len());

    let turned = at_start.turned(true, 0).expect("it turns on");
    assert_eq!(turned, (1, 0));
    let moved = strip(&CellMeasure, area, &widths, 0, Some(turned));
    assert_eq!(moved.tabs[0].0, 1);
    assert!(moved.before.is_some());
    let other = strip(&CellMeasure, area, &widths, 2, Some(turned));
    let fresh = strip(&CellMeasure, area, &widths, 2, None);
    assert_eq!(other, fresh, "another tab in front lets go of the turn");
}

/// What a strip draws: each tab's name, the one in front in its style, its × or unsaved dot
/// in its last columns but one, and a region per tab with its label and state.
#[test]
fn each_tab_draws_its_name_its_mark_and_its_region() {
    let theme = Theme::default();
    let look = Look {
        theme: &theme,
        measure: &CellMeasure,
    };
    let tabs = [tab("a.txt", true, false), tab("b.txt", false, true)];
    let widths: Vec<u16> = tabs.iter().map(|t| width(&CellMeasure, t)).collect();
    let area = Rect::new(0, 0, 30, 1);
    let strip = strip(&CellMeasure, area, &widths, 0, None);
    let mut grid = Grid::new(30, 1, Style::default());
    draw(&mut grid, look, area, &tabs, &strip, Some((12, 0)));
    let row: String = (0..30)
        .map(|x| grid.cell(x, 0).symbol.as_str().to_string())
        .collect();
    // Each tab has its two columns before its name, and one parts the two.
    assert_eq!(row.trim_end(), "  a.txt ×    b.txt ●");
    let (shown, front) = (grid.cell(2, 0).style, front_style(look));
    assert_eq!(
        (shown.fg, shown.bg, shown.bold),
        (front.fg, front.bg, front.bold)
    );
    let regions: Vec<_> = (grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }))
        .map(|r| (r.label.clone().unwrap(), r.state))
        .collect();
    assert_eq!(
        regions,
        [
            ("a.txt".into(), region::SELECTED),
            ("b.txt".into(), region::DIRTY | region::HOVER),
        ]
    );
}
