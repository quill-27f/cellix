//! Review's page in a window, against a server stood in for by hand: where the scroll stands
//! while rows are on their way, and what's asked for (codex-review on #134's first slice, 3
//! and 6).

use cellix_wire::page::{Fill, Head as PageHead};
use cellix_wire::review::{Basis, DiffHead, Row, RowKind, Side};

use super::*;

const PAGE: ObjectId = 77;
const ROWS: u32 = 400;

/// Every row changed, so each draws as two lines.
fn row(n: u32) -> (u64, Row) {
    let side = |words: &str| Side {
        number: n as usize + 1,
        text: format!("{words} {n:03}"),
        changed: Vec::new(),
        moved: false,
    };
    let row = Row::Line {
        left: Some(side("was")),
        right: Some(side("now")),
        kind: RowKind::Changed,
    };
    (u64::from(n) + 1, row)
}

fn page_head() -> Box<PageHead<DiffHead>> {
    Box::new(PageHead {
        id: PAGE,
        revision: 1,
        rows: ROWS,
        of: DiffHead {
            path: "long.txt".into(),
            basis: Basis::Tree,
            title: String::new(),
            hunks: Vec::new(),
            new_lines: ROWS,
            drawn: 2 * ROWS,
        },
    })
}

fn opened() -> Fixture {
    let mut f = fixture("one\n");
    f.replica.minor = cellix_wire::MINOR;
    let out = f.window.resize(&mut f.replica, (80, 24));
    f.take(out);
    f.draw();
    f.sent.clear();
    f.batch(0, vec![Change::DiffHead(page_head())]);
    f.draw();
    f
}

/// The watches of the page sent since the last look.
fn watches(f: &mut Fixture) -> Vec<Watch> {
    (std::mem::take(&mut f.sent).into_iter())
        .filter_map(|m| match m {
            ClientMsg::Watch(watch) if watch.id == PAGE => Some(watch),
            _ => None,
        })
        .collect()
}

/// Answers `watches` as the server does: what each needs, for its generation.
fn answer(f: &mut Fixture, watches: &[Watch]) {
    answer_since(f, watches, 1);
}

/// As `answer`, with the last snapshot at batch `reset`.
fn answer_since(f: &mut Fixture, watches: &[Watch], reset: u64) {
    let fills = (watches.iter())
        .flat_map(|w| w.need.iter().map(move |n| (w.generation, *n)))
        .map(|(generation, need)| {
            Change::DiffRows(Fill {
                id: PAGE,
                revision: 1,
                generation,
                reset,
                first: need.start,
                rows: (need.start..need.end.min(ROWS)).map(row).collect(),
            })
        })
        .collect();
    f.batch(0, fills);
    f.draw();
}

/// The first numbered row in view.
fn first(f: &Fixture) -> Option<u32> {
    let text = f.grid.text();
    (0..ROWS)
        .find(|n| text.contains(&format!("now {n:03}")) || text.contains(&format!("was {n:03}")))
}

/// Scrolled into rows that haven't come, the window stays where it was scrolled to: the row
/// it stood on before isn't found again once the new ones come.
#[test]
fn a_scroll_into_rows_not_yet_here_stays_there_once_they_come() {
    let mut f = opened();
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    assert_eq!(first(&f), Some(0), "{}", f.grid.text());
    f.wheel(true);
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    let near = first(&f).expect("rows");
    for _ in 0..100 {
        f.wheel(true);
    }
    let stood = f.window.review.view.top;
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    let there = first(&f).expect("rows where it was scrolled to");
    assert!(there > near + 50, "back at {there} from {near}");
    // Each row is two lines, come or not, so the fill moves nothing.
    assert!(
        f.window.review.view.top.abs_diff(stood) <= 1,
        "{} from {stood}",
        f.window.review.view.top
    );
    // Rows let go of on the way back don't hold it either.
    for _ in 0..400 {
        f.wheel(false);
    }
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    assert_eq!(first(&f), Some(0));
}

/// The scroll is as long before the rows come as after: the head says how many lines they
/// draw as.
#[test]
fn the_head_says_how_far_the_page_scrolls_before_its_rows_come() {
    let mut f = opened();
    let area = f.window.review.area;
    let before = f.window.review.view.scrolling(area).2;
    assert!(before >= 2 * ROWS as usize, "{before}");
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    assert_eq!(f.window.review.view.scrolling(area).2, before);
}

/// A window made taller asks at once for the rows its new height shows, not for as many as
/// it drew before.
#[test]
fn a_taller_window_asks_for_the_rows_it_now_shows() {
    let mut f = opened();
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    let out = f.window.resize(&mut f.replica, (80, 200));
    f.take(out);
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    assert!(watches(&mut f).is_empty(), "what it asked for was enough");
    let holes =
        (f.replica.diff(PAGE).unwrap().rows).missing(&[cellix_wire::state::Lines::new(0, 98)]);
    assert_eq!(holes, [], "{}", f.grid.text());
}

/// A snapshot that sends the page again under the same name starts it again: the window asks
/// for what it shows, though it asked for the same before.
#[test]
fn a_page_sent_again_by_a_snapshot_is_asked_for_again() {
    let mut f = opened();
    let asked = watches(&mut f);
    answer(&mut f, &asked);
    let shell = Shell {
        revision: 2,
        tabs: vec![tab(A, "a.txt", false)],
        active: Some(A),
        ..Shell::default()
    };
    let applied = (f.replica)
        .snapshot(Snapshot {
            epoch: 2,
            seq: f.seq + 1,
            objects: vec![
                Object::Shell(shell),
                Object::Diff {
                    head: page_head(),
                    fills: Vec::new(),
                },
            ],
            through: 0,
        })
        .unwrap();
    f.seq += 1;
    let out = f.window.applied(&mut f.replica, &applied);
    f.take(out);
    let asked = watches(&mut f);
    assert!(
        asked.iter().any(|w| w.need.iter().any(|n| n.start == 0)),
        "{asked:?}"
    );
    let reset = f.seq;
    answer_since(&mut f, &asked, reset);
    assert_eq!(first(&f), Some(0), "{}", f.grid.text());
}
