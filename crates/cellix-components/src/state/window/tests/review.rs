//! Review's page in a window, against a server stood in for by hand: where the scroll stands
//! while rows are on their way, and what's asked for (codex-review on #134's first slice, 3
//! and 6).

use cellix_wire::page::{Fill, Head as PageHead};
use cellix_wire::review::{Basis, DiffHead, HunkHead, Press, Row, RowKind, Side};

use super::super::question::WAIT;
use super::super::review_read;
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
            around: None,
            said: None,
            asking: None,
            undo: None,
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
                Object::Shell(Box::new(shell)),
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
        // Its title answers the whole of it, and says so beside the pair.
        (Basis::Proposal, "", "ile", &PROPOSED),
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
                let whole = (shown.lines()).any(|l| {
                    l.contains("[Accept]") && (l.contains("Whole file") || l.contains("File"))
                });
                assert_eq!(whole, basis == Basis::Proposal, "{what}");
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

/// A page of two changes: one of 40 changed lines, taller than the window, then one of two.
fn two_changes() -> Vec<(u64, Row)> {
    let line = |n: u32| (100 + u64::from(n), row(n).1);
    let mut rows = vec![(1, Row::Header(0))];
    rows.extend((0..40).map(line));
    rows.push((2, Row::Header(1)));
    rows.extend((40..42).map(line));
    rows
}

fn changes_head(revision: u64) -> Box<PageHead<DiffHead>> {
    let hunk = |from: usize, len: usize| HunkHead {
        hunk: cellix_wire::review::Hunk {
            old_start: from,
            old_len: len,
            new_start: from,
            new_len: len,
        },
        label: String::new(),
        kept: false,
    };
    let mut head = page_head();
    head.revision = revision;
    head.rows = two_changes().len() as u32;
    head.of.hunks = vec![hunk(0, 40), hunk(40, 2)];
    head.of.new_lines = 42;
    head.of.drawn = 2 + 2 * 42;
    head
}

/// Opens the page of `two_changes`; its rows come as they're asked for (`feed`).
fn changes() -> Fixture {
    let mut f = fixture("one\n");
    f.replica.minor = cellix_wire::MINOR;
    let out = f.window.resize(&mut f.replica, (80, 24));
    f.take(out);
    f.sent.clear();
    f.batch(0, vec![Change::DiffHead(changes_head(1))]);
    f
}

/// Answers every watch of the page with its rows, till none is asked for. Nothing is drawn.
fn feed(f: &mut Fixture) {
    loop {
        let fills: Vec<Change> = (watches(f).iter())
            .flat_map(|w| w.need.iter().map(move |n| (w.generation, w.revision, *n)))
            .map(|(generation, revision, need)| {
                Change::DiffRows(Fill {
                    id: PAGE,
                    revision,
                    generation,
                    reset: 1,
                    first: need.start,
                    rows: two_changes()[need.start as usize..]
                        .iter()
                        .take((need.end - need.start) as usize)
                        .cloned()
                        .collect(),
                })
            })
            .collect();
        if fills.is_empty() {
            return;
        }
        f.batch(0, fills);
    }
}

/// Draws the window and has it stand there `ms` before now.
fn stand(f: &mut Fixture, ms: u64) {
    f.draw_only();
    f.window.unseen();
    let then = std::time::Instant::now() - std::time::Duration::from_millis(ms);
    f.window.presented_at(then);
    f.draw_only();
}

/// Reads the page a wheel's step at a time to its end, or back to its top.
fn read_on(f: &mut Fixture, down: bool) {
    for _ in 0..60 {
        if down && f.grid.text().contains("End of this file's changes.") {
            return;
        }
        f.wheel(down);
        feed(f);
        f.draw();
    }
}

/// Scrolls `steps` of the wheel at once, over what's between.
fn jump(f: &mut Fixture, down: bool, steps: u8) {
    let kind = match down {
        true => MouseKind::ScrollDown,
        false => MouseKind::ScrollUp,
    };
    f.input(Input::Mouse {
        kind,
        steps,
        x: 10.5,
        y: 3.5,
        mods: Mods::default(),
    });
    feed(f);
    f.draw();
}

/// Presses the first button on the screen that says `label`.
fn press_on(f: &mut Fixture, label: &str) {
    let text = f.grid.text();
    let (y, x) = (text.lines().enumerate())
        .find_map(|(y, line)| Some((y, line[..line.find(label)?].chars().count())))
        .unwrap_or_else(|| panic!("no {label}:\n{text}"));
    f.press(x as u16 + 1, y as u16);
}

/// The presses on Review sent since the last look, each with its target and revision.
fn pressed(f: &mut Fixture) -> Vec<(ObjectId, u64, Press)> {
    (std::mem::take(&mut f.sent).into_iter())
        .filter_map(|m| match m {
            ClientMsg::Act(act) => match act.action {
                Action::Review(press) => Some((act.target, act.revision, press)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn ready(f: &Fixture) -> Vec<usize> {
    let view = &f.window.review.view;
    (view.page_drawn().1.iter())
        .filter(|head| (head.keep()).is_some_and(|at| view.ready.borrow().contains(&at)))
        .map(|head| head.hunk)
        .collect()
}

/// Keep on a change taller than the window waits for its last row to have been on the screen,
/// over time and not at once, and says what's missing till then (claude-1's ruling). Then it
/// names the page, the revision and the change's own header row.
#[test]
fn keep_waits_until_every_row_of_its_change_was_on_the_screen() {
    let mut f = changes();
    feed(&mut f);
    stand(&mut f, 400);
    assert_eq!(ready(&f), [] as [usize; 0]);
    press_on(&mut f, "[Keep]");
    assert_eq!(pressed(&mut f), []);
    assert_eq!(f.window.said.as_deref(), Some(review_read::TO_THE_END));

    // Its end alone isn't all of it.
    jump(&mut f, true, 22);
    assert!(f.grid.text().contains("now 039"), "{}", f.grid.text());
    jump(&mut f, false, 100);
    stand(&mut f, 400);
    press_on(&mut f, "[Keep]");
    assert_eq!(pressed(&mut f), []);
    assert_eq!(f.window.said.as_deref(), Some(review_read::ALL_OF_IT));

    read_on(&mut f, true);
    read_on(&mut f, false);
    stand(&mut f, 400);
    assert_eq!(ready(&f), [0], "{}", f.grid.text());
    press_on(&mut f, "[Keep]");
    let sent = pressed(&mut f);
    let [(PAGE, 1, Press::Keep { header: 1, ms })] = sent[..] else {
        panic!("{sent:?}");
    };
    assert!((400..10_000).contains(&ms), "{ms}");
}

#[test]
fn a_ready_keep_has_its_fill_in_a_text_terminal() {
    let mut f = changes();
    feed(&mut f);
    read_on(&mut f, true);
    read_on(&mut f, false);
    stand(&mut f, 400);
    assert_eq!(ready(&f), [0]);
    let button = |label: &str| {
        (0..f.grid.height())
            .find_map(|y| {
                let row = f.grid.row_text(y);
                let x = row[..row.find(label)?].chars().count() as u16;
                Some(f.grid.cell(x + 1, y).style)
            })
            .unwrap_or_else(|| panic!("{label} missing: {}", f.grid.text()))
    };
    let theme = &f.window.theme;
    let keep = button("[Keep]");
    assert_eq!(keep.bg, theme.button);
    assert_eq!(keep.fg, theme.button_text);
    assert_eq!(button("[Discard]").bg, theme.quiet_button(theme.text.bg));
}

/// The button stands where it is 300 ms before a press on it counts: one that has just come
/// there, by a scroll or as the window comes back, isn't what the person aimed at. The window
/// asks to be drawn again once it can be pressed.
#[test]
fn keep_waits_until_its_button_has_stood_there() {
    let mut f = changes();
    feed(&mut f);
    f.draw();
    read_on(&mut f, true);
    f.window.unseen();
    f.draw();
    assert_eq!(ready(&f), [] as [usize; 0]);
    let wake = f.window.wake().expect("drawn again by itself");
    let left = wake.saturating_duration_since(std::time::Instant::now());
    assert!(left <= WAIT, "{left:?}");
    press_on(&mut f, "[Keep]");
    assert_eq!(pressed(&mut f), []);
    assert_eq!(f.window.said.as_deref(), Some(review_read::JUST_THERE));

    stand(&mut f, 400);
    assert_eq!(ready(&f), [1]);
    assert_eq!(f.window.wake(), None, "nothing left to wait for");
    press_on(&mut f, "[Keep]");
    assert!(matches!(
        pressed(&mut f)[..],
        [(PAGE, 1, Press::Keep { header: 2, .. })]
    ));
}

#[test]
fn keep_to_an_older_server_stays_dim_and_leaves_no_timer() {
    let mut f = changes();
    f.replica.minor = cellix_wire::state::REVIEW_PRESS_SINCE - 1;
    feed(&mut f);
    f.draw();
    read_on(&mut f, true);
    stand(&mut f, 400);
    assert_eq!(lit(&f), 0);
    assert_eq!(f.window.wake(), None);
    press_on(&mut f, "[Keep]");
    assert_eq!(pressed(&mut f), []);
    assert!(
        f.window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("Update the server"))
    );
}

/// How many buttons are drawn filled, as one that can be pressed is.
fn lit(f: &Fixture) -> usize {
    let button = f.window.theme.button;
    (f.grid.paint.iter())
        .filter(|p| matches!(p, cellix_render::Paint::Panel { fill: Some(c), .. } if *c == button))
        .count()
}

/// A Keep that could be pressed and has moved is another button to the person: it's grey from
/// the first draw that shows it there, and lights again by itself (codex-review on Keep, 4).
#[test]
fn a_keep_that_moved_is_grey_from_its_first_draw_there() {
    let mut f = changes();
    feed(&mut f);
    f.draw();
    read_on(&mut f, true);
    stand(&mut f, 400);
    assert_eq!(ready(&f), [1]);
    let filled = lit(&f);
    f.input(Input::Mouse {
        kind: MouseKind::ScrollUp,
        steps: 1,
        x: 10.5,
        y: 3.5,
        mods: Mods::default(),
    });
    f.draw_only();
    assert!(f.grid.text().contains("[Keep]"), "{}", f.grid.text());
    assert_eq!(ready(&f), [] as [usize; 0], "in the first draw");
    assert_eq!(lit(&f), filled - 1);
    f.window.presented();
    assert!(f.window.wake().is_some(), "and lights by itself");
    stand(&mut f, 400);
    assert_eq!(ready(&f), [1]);
}

/// A button not ready doesn't look like one that is.
#[test]
fn a_keep_that_waits_is_drawn_as_one_that_cant_be_pressed_yet() {
    let mut f = changes();
    feed(&mut f);
    f.draw();
    read_on(&mut f, true);
    f.window.unseen();
    f.draw();
    assert!(f.grid.text().contains("[Keep]"));
    let waits = lit(&f);
    stand(&mut f, 400);
    assert_eq!(lit(&f), waits + 1);
}

/// What was read is read of one revision: the page changed, nothing of it has been, and a
/// press on the button as it was drawn before isn't sent.
#[test]
fn a_page_that_changed_is_read_again_before_keep() {
    let mut f = changes();
    feed(&mut f);
    f.draw();
    read_on(&mut f, true);
    stand(&mut f, 400);
    assert_eq!(ready(&f), [1]);
    // The change comes, and the person presses what still stands on the screen.
    f.batch(
        0,
        vec![Change::DiffEdits(Box::new(cellix_wire::page::Edits {
            from: 1,
            edits: Vec::new(),
            head: *changes_head(2),
        }))],
    );
    press_on(&mut f, "[Keep]");
    assert_eq!(pressed(&mut f), []);
    assert_eq!(f.window.said.as_deref(), Some(review_read::CHANGED));
    feed(&mut f);
    f.draw_only();
    assert_eq!(ready(&f), [] as [usize; 0]);
}

/// Rows under something that floats over the page aren't read, though they're drawn.
#[test]
fn rows_under_the_palette_arent_read() {
    let mut f = changes();
    feed(&mut f);
    f.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert!(f.window.palette.is_open());
    stand(&mut f, 400);
    assert_ne!(
        f.window.review.view.page_drawn().0,
        [],
        "rows drawn under it"
    );
    assert_eq!(f.window.review.read.of(), None);
    // Closed, what's shown is read from then on.
    f.input(Input::Key {
        key: Key::Esc,
        mods: Mods::default(),
        repeat: false,
    });
    assert_eq!(f.window.review.read.of(), Some((PAGE, 1)));
}
