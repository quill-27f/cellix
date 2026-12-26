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
            files: None,
            carried: true,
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

/// The page opened with this basis and title, in a window this wide.
fn compared(basis: Basis, title: &str, path: &str, width: u16) -> String {
    compared_name(basis, title, path, width, true)
}

#[test]
fn a_display_only_diff_name_offers_no_hunk_actions() {
    let shown = compared_name(Basis::Tree, "", "display.txt", 100, false);
    assert!(shown.contains("can't handle this name"), "{shown}");
    assert!(
        !shown.contains("Keep") && !shown.contains("Discard"),
        "{shown}"
    );
}

fn compared_name(basis: Basis, title: &str, path: &str, width: u16, carried: bool) -> String {
    let mut f = fixture("one\n");
    f.replica.minor = cellix_wire::MINOR;
    let out = f.window.resize(&mut f.replica, (width, 24));
    f.take(out);
    let mut head = page_head();
    head.of.basis = basis;
    head.of.title = title.into();
    head.of.path = path.into();
    head.of.carried = carried;
    head.of.hunks = vec![cellix_wire::review::HunkHead {
        hunk: cellix_wire::review::Hunk {
            old_start: 0,
            old_len: 1,
            new_start: 0,
            new_len: 1,
        },
        label: "Change 1".into(),
        kept: false,
    }];
    f.batch(0, vec![Change::DiffHead(head)]);
    f.draw();
    let watch = watches(&mut f).pop().expect("a watch");
    let rows = vec![(1, Row::Header(0)), (2, row(0).1)];
    let fill = Fill {
        id: PAGE,
        revision: 1,
        generation: watch.generation,
        reset: 1,
        first: 0,
        rows,
    };
    f.batch(0, vec![Change::DiffRows(fill)]);
    f.draw();
    f.grid.text()
}

/// Whatever a diff compares, the window says so beside the file, at every width and however
/// long the file's path, and offers only what can be done with it: a proposal is accepted or
/// rejected, the working tree's changes kept or discarded, and the rest is only read. Nobody
/// acts on a diff whose basis they can't see (claude-1's ruling on finding 2).
#[test]
fn a_diff_says_what_its_compared_with_and_offers_only_what_that_allows() {
    const TREE: [&str; 2] = ["Keep", "Discard"];
    const PROPOSED: [&str; 2] = ["Accept", "Reject"];
    let turn = |until: Option<&str>| Basis::Turn {
        commit: "abc".into(),
        until: until.map(Into::into),
    };
    let unknown = Basis::Unknown("a_basis_from_later".into());
    let cases: [(Basis, &str, &str, &[&str]); 9] = [
        (Basis::Tree, "", "since the last commit", &TREE),
        (
            turn(None),
            "since \u{201c}Fix it\u{201d}",
            "since \u{201c}Fix it\u{201d}",
            &TREE,
        ),
        (
            turn(Some("def")),
            "in the turn \u{201c}Fix it\u{201d}",
            "in the turn \u{201c}Fix",
            &[],
        ),
        (
            Basis::Commit("abc".into()),
            "abc1234 Tidy",
            "abc1234 Tidy",
            &[],
        ),
        (
            Basis::Stash("abc".into()),
            "stash: Later",
            "stash: Later",
            &[],
        ),
        (Basis::File, "against main", "against main", &[]),
        (
            Basis::Branch {
                agent: "codex".into(),
            },
            "codex's work on fix",
            "codex's work on fix",
            &[],
        ),
        (Basis::Proposal, "", "a proposed change", &PROPOSED),
        // From a later server, which gave no words: it says it can't tell.
        (unknown, "", "compared with", &[]),
    ];
    let long = "a/very/long/path/to/some/deeply/nested/folder/of/the/project/long.txt";
    for (basis, title, says, offers) in cases {
        for width in [40, 60, 88, 140] {
            for path in ["long.txt", long] {
                let shown = compared(basis.clone(), title, path, width);
                let what = format!("{basis:?} at {width}, {path}: {shown}");
                assert!(shown.contains(says), "{what}");
                assert!(shown.contains(".txt"), "{what}");
                for button in TREE.iter().chain(&PROPOSED) {
                    let offered = shown.contains(&format!("[{button}]"));
                    assert_eq!(offered, offers.contains(button), "{button}: {what}");
                }
            }
        }
    }
}

/// Words a drawn column measures otherwise than their letters do, a keycap, a flag, a family
/// and an accent of its own, are cut by the columns they're drawn in, with the file's name
/// still beside them (codex-review on f0a1f1907, 22).
#[test]
fn a_title_of_joined_letters_is_cut_by_the_columns_it_draws() {
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    for joined in ["#\u{fe0f}", "\u{1f1eb}\u{1f1f7}", family, "e\u{301}"] {
        for width in [40, 41, 60, 88] {
            let shown = compared(Basis::File, &joined.repeat(120), "x", width);
            let title = shown.lines().find(|l| l.contains('\u{2026}'));
            let title = title.unwrap_or_else(|| panic!("no title at {width}: {shown}"));
            assert!(title.contains("x  "), "{joined:?} at {width}: {title}");
        }
        let path = format!("{}/x.txt", joined.repeat(80));
        let shown = compared(Basis::File, "against main", &path, 40);
        assert!(shown.contains("x.txt"), "{joined:?}: {shown}");
        assert!(shown.contains("against main"), "{joined:?}: {shown}");
    }
}

/// Where there are pictures the page is drawn as the frame route draws it, by the client's own
/// measure: what the diff is compared with is quiet words beside the title, not the accent's, and
/// that there's nothing to show is a bold line in the headings' colour with a quiet one under it.
/// Buttons are as wide as their words need. The page's tab has the one × and the line that says
/// it's in front (108-state-review-88).
#[test]
fn reviews_title_is_drawn_by_the_clients_measure_with_one_close() {
    let pictures: std::rc::Rc<dyn cellix_render::Measure> = std::rc::Rc::new(Pictures);
    let theme = opened().window.theme;
    let quiet = (theme.status.fg, false);
    for (path, words, look) in [
        ("long.txt", "since the last commit", quiet),
        ("", "No changes to review", (theme.heading, true)),
        ("", "Edits since the last commit show up here", quiet),
    ] {
        let mut f = opened();
        let mut head = page_head();
        head.revision = 2;
        head.of.path = path.into();
        f.batch(0, vec![Change::DiffHead(head)]);
        let mut client = crate::state::Client::new((80, 24));
        client.replica = f.replica;
        client.window = f.window;
        let mut grid = cellix_render::Grid::new(1, 1, theme.text);
        client.draw(&mut grid, &pictures);
        let said = (grid.paint.iter()).find_map(|p| match p {
            cellix_render::Paint::Text {
                text, color, font, ..
            } if text.contains(words) => Some((*color, font.bold)),
            _ => None,
        });
        let said = said.unwrap_or_else(|| panic!("no {words:?}: {}", grid.text()));
        assert_eq!(said, look, "{words}");
        let closes = grid.text().matches('\u{d7}').count();
        assert_eq!(closes, 1, "{words}: {}", grid.text());
        assert!(client.window.review.view.measure.is_some());
    }
}

/// The list of files beside the diff is there for its files: with none, the words that say so
/// have the page (108-state-review-empty-140). Its heading has no line of its own under it, as
/// the tab row's is just above and the title beside it has none (108-state-review-140).
#[test]
fn reviews_list_goes_with_its_files_and_draws_no_half_line() {
    let list = |path: &str| {
        let mut f = opened();
        let out = f.window.resize(&mut f.replica, (140, 24));
        f.take(out);
        let mut head = page_head();
        head.revision = 2;
        head.of.path = path.into();
        f.batch(0, vec![Change::DiffHead(head)]);
        f.window.draw(&f.replica, &mut f.grid, &Pictures);
        let area = f.window.review.area;
        let lines = (f.grid.paint.iter()).filter(|p| match p {
            cellix_render::Paint::Panel { bounds, fill, .. } => {
                let row = cellix_render::Bounds::cells(0.0, f32::from(area.y), 1.0, 1.0);
                *fill == Some(f.window.theme.border)
                    && bounds.y >= row.y
                    && bounds.y + bounds.h <= row.y + row.h
            }
            _ => false,
        });
        let lines = lines.count();
        (f.grid.text(), lines)
    };
    let (some, lines) = list("long.txt");
    assert!(some.contains("CHANGES"), "{some}");
    assert_eq!(lines, 0, "a line under half the header");
    let (none, _) = list("");
    assert!(none.contains("No changes to review"), "{none}");
    assert!(!none.contains("CHANGES"), "{none}");
}

/// A Review with nothing to show says so on a line of its own, a clear row under the tabs, and
/// under it when there will be something, by what it compares with: wrapped where the window is
/// narrow, no word lost (ReviewEmpty134 on the canvas).
#[test]
fn a_review_with_nothing_to_show_says_what_it_waits_for() {
    let label = "make the queue drop its oldest item once it is full";
    let since = |until: Option<&str>| Basis::Turn {
        commit: "a".repeat(40),
        until: until.map(String::from),
    };
    for (basis, title, line) in [
        (
            Basis::Tree,
            String::new(),
            "Edits since the last commit show up here".to_string(),
        ),
        (
            since(None),
            format!("since \u{201c}{label}\u{201d}"),
            format!("Edits since \u{201c}{label}\u{201d} show up here"),
        ),
        (
            since(Some("b")),
            format!("in the turn \u{201c}{label}\u{201d}"),
            format!("Nothing changed in the turn \u{201c}{label}\u{201d}"),
        ),
        (
            Basis::Commit("c".into()),
            "abc1234 Bound it".into(),
            "abc1234 Bound it".into(),
        ),
    ] {
        for width in [30, 88] {
            let mut f = opened();
            let out = f.window.resize(&mut f.replica, (width, 24));
            f.take(out);
            let mut head = page_head();
            head.revision = 2;
            head.of.path = String::new();
            (head.of.basis, head.of.title) = (basis.clone(), title.clone());
            f.batch(0, vec![Change::DiffHead(head)]);
            f.window
                .draw(&f.replica, &mut f.grid, &cellix_render::CellMeasure);
            let area = f.window.review.area;
            let row = |y: u16| {
                let text: String = (f.grid.row_text(y).chars())
                    .skip(area.x.into())
                    .take(area.w.into())
                    .collect();
                text.trim().to_string()
            };
            assert_eq!(row(area.y), "", "{width}: {}", f.grid.text());
            assert_eq!(row(area.y + 1), "No changes to review", "{width}");
            let rest: Vec<String> = (area.y + 2..area.bottom())
                .map(row)
                .take_while(|r| !r.is_empty())
                .collect();
            assert_eq!(rest.join(" "), line, "{width}");
        }
    }
}
