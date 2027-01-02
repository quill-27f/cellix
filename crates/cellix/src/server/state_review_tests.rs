//! Review on the state route (#134, wire 1.49): a window at 49 is offered the diff page
//! of the file its view's Review shows, watches its rows around what it shows and draws them
//! as the frame route's view does; one before 49 is never sent a page. A page's rows change
//! by edits from the revision the window holds, and a watch of an older one gets no rows.

use super::state::{self, Link, Shared};
use super::state_harness::*;
use super::*;
use cellix_components::state::Client;
use cellix_render::CellMeasure;
use cellix_wire::review::{Press, Row};
use cellix_wire::state::{Action, Change, Lines, Object, REVIEW_SINCE, SHELL, Watch};
use cellix_wire::{Input, Mods, MouseKind, SettingsScope};

pub(super) fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

/// `long.txt` of `rows` lines committed, then changed every `every` lines: as many cards.
pub(super) fn repo(rows: usize, every: usize) -> (tempfile::TempDir, Core, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let old: String = (0..rows).map(|n| format!("row {n:03}\n")).collect();
    std::fs::write(root.join("long.txt"), &old).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "base"]);
    let mut new = old.clone();
    for n in (0..rows).step_by(every) {
        new = new.replace(&format!("row {n:03}\n"), &format!("row {n:03} changed\n"));
    }
    std::fs::write(root.join("long.txt"), &new).unwrap();
    let app = App::new(root, (100, 30));
    (dir, Core::new(app, None), new)
}

/// Opens Review from the window's palette, as the person does, and waits for its page.
fn open_review(core: &mut Core, client: &mut StateClient) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed("Git: Review Changes");
    client.key(Key::Enter, false);
    settle_until(core, &mut [client], |c| {
        let window = &c[0].state.window;
        (window.review.id).is_some_and(|id| c[0].state.replica.diff(id).is_some())
            && text_of(&c[0].grid).contains("changed")
    });
}

/// Runs `f` under the view of the last window that attached.
fn in_its_view<R>(core: &mut Core, f: impl FnOnce(&mut App) -> R) -> R {
    let view = core.clients.last().expect("a window").view;
    core.app.with_view(view, f)
}

fn page(client: &StateClient) -> &cellix_components::state::replica::Diff {
    let id = client.state.window.review.id.expect("a page shown");
    client.state.replica.diff(id).expect("held")
}

/// Takes what came as `StateClient::take` does, and says what it was.
fn take_noting(client: &mut StateClient) -> Vec<ServerMsg> {
    let mut seen = Vec::new();
    while let Some(msg) = client.conn.try_recv() {
        seen.push(msg.clone());
        if Client::wants(&msg) {
            let out = client.state.take(msg);
            client.out(out);
        }
    }
    let cells: std::rc::Rc<dyn cellix_render::Measure> = std::rc::Rc::new(CellMeasure);
    client.state.draw(&mut client.grid, &cells);
    seen
}

fn diff_changes(msgs: &[ServerMsg]) -> Vec<Change> {
    (msgs.iter())
        .filter_map(|m| match m {
            ServerMsg::Delta(delta) => Some(delta.changes.clone()),
            _ => None,
        })
        .flatten()
        .filter(|c| {
            matches!(
                c,
                Change::DiffHead(_)
                    | Change::DiffRows(_)
                    | Change::DiffEdits(_)
                    | Change::DiffColours { .. }
            )
        })
        .collect()
}

/// What Cellix 0.41.0 calls itself: it has no Review on the state route, though its minor is
/// past 1.45, which this was before it came out. By its number, not by `REVIEW_SINCE`, so a gate
/// put back under it fails.
const V0_41: u16 = 46;

/// claude-1's condition on the gate: a window before 49 is never sent a page, though Review
/// shows a file; one at 49 is, from its first snapshot.
#[test]
fn a_window_before_1_49_is_never_sent_a_diff_page() {
    let (_dir, mut core, _) = repo(40, 10);
    core.app_mut().state_open_review();
    let deadline = Instant::now() + Duration::from_secs(60);
    while core.app().state_review().is_none() {
        assert!(Instant::now() < deadline, "Review never read the change");
        core.step(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut shared = Shared::default();
    for (minor, offered) in [
        (V0_41, false),
        (47, false),
        (48, false),
        (REVIEW_SINCE, true),
    ] {
        let mut link = Link::for_minor(1, 1, minor, cellix_wire::Link::default());
        let kinds = link.start().kinds;
        assert_eq!(
            kinds.iter().any(|k| k == "Diff"),
            offered,
            "{minor}: {kinds:?}"
        );
        let first = link.first(core.app(), &mut shared, 30);
        let mut sent = (first.objects.iter())
            .filter(|o| matches!(o, Object::Diff { .. }))
            .count();
        for _ in 0..4 {
            core.step(Instant::now());
            let (msgs, _) = link.due(core.app(), &mut shared);
            sent += diff_changes(&msgs).len();
            for msg in &msgs {
                if let ServerMsg::Delta(delta) = msg {
                    link.applied(delta.seq);
                }
            }
        }
        assert_eq!(sent > 0, offered, "at minor {minor}");
    }
}

/// #134's slice, test 3: rows come unwrapped and a window draws Review's cards from them at
/// both widths, the changed lines where the frame route has them; the cards' rows it hasn't
/// been sent draw empty, never as rows of another revision.
#[test]
fn a_state_window_draws_review_from_its_page_at_40_and_88_columns() {
    for width in [40, 88] {
        let (_dir, mut core, _) = repo(60, 15);
        let mut client = StateClient::attach_at(&mut core, (width, 30), REVIEW_SINCE);
        settle(&mut core, &mut [&mut client]);
        open_review(&mut core, &mut client);
        let shown = text_of(&client.grid);
        assert!(shown.contains("long.txt"), "{width}: {shown}");
        assert!(shown.contains("row 000 changed"), "{width}: {shown}");
        assert!(shown.contains("row 015 changed"), "{width}: {shown}");
        let diff = page(&client);
        assert_eq!(diff.head.hunks.len(), 4, "{width}");
        assert!(!diff.rows.is_empty());
        // What it holds is what it watches: no more than a screen either side of a screen.
        assert!(diff.rows.held().count() <= 3 * 30, "{width}");
    }
}

/// #134's slice, test 2b: scrolling a long diff end to end keeps what's held to the rows
/// around what's shown and the anchor, and every row shown has come by the time it settles.
#[test]
fn scrolling_a_long_diff_end_to_end_keeps_the_cache_to_its_ranges() {
    let (_dir, mut core, _) = repo(400, 8);
    let rows = 24;
    let mut client = StateClient::attach_at(&mut core, (88, rows), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    let total = page(&client).rows.len();
    assert!(
        total > 3 * u32::from(rows),
        "a page longer than the cache: {total}"
    );
    let area = client.state.window.review.area;
    let wheel = Input::Mouse {
        kind: MouseKind::ScrollDown,
        steps: 4,
        x: f32::from(area.x + area.w / 2),
        y: f32::from(area.y + area.h / 2),
        mods: Mods::default(),
    };
    let mut most = 0;
    for _ in 0..400 {
        client.input(wheel.clone());
        settle(&mut core, &mut [&mut client]);
        most = most.max(page(&client).rows.held().count());
        if text_of(&client.grid).contains("End of this file's changes.") {
            break;
        }
    }
    let shown = text_of(&client.grid);
    assert!(
        shown.contains("End of this file's changes."),
        "never reached the end:\n{shown}"
    );
    assert!(shown.contains("row 392 changed"), "{shown}");
    assert!(
        most <= 3 * usize::from(rows) + 1,
        "held {most} rows of {total}: the cache grew with the scroll"
    );
}

/// #134's slice, tests 1 and 2a over the server: the file changes under a window, and its
/// page moves on by edits from the revision it holds; a watch naming the revision before,
/// sent before those edits came, gets no rows, and the window's own watch after them fills
/// what it shows at the new revision, so it never draws a row of one beside the other.
#[test]
fn a_watch_of_an_older_revision_gets_no_rows_and_the_window_refills_at_the_new_one() {
    let (dir, mut core, new) = repo(60, 15);
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut client = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    let id = client.state.window.review.id.unwrap();
    let before = page(&client).rows.revision();

    // A change in the first card: the rows from it on are cut and added again.
    let edited = new.replace("row 001\n", "row 001 edited\n");
    std::fs::write(root.join("long.txt"), edited).unwrap();
    let mut edits = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while page(&client).rows.revision() == before {
        assert!(Instant::now() < deadline, "the page never moved on");
        core.step(Instant::now());
        edits.extend(diff_changes(&take_noting(&mut client)));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        edits
            .iter()
            .any(|c| matches!(c, Change::DiffEdits(e) if e.from == before)),
        "{edits:?}"
    );
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("row 001 edited")
    });

    // A watch made before those edits came: it names the revision before.
    let generation = page(&client).rows.generation() + 1;
    client.send(&ClientMsg::Watch(Watch {
        id,
        generation,
        ranges: vec![Lines::new(0, 40)],
        need: vec![Lines::new(0, 40)],
        resolution: 0,
        revision: before,
    }));
    let mut late = Vec::new();
    for _ in 0..6 {
        core.step(Instant::now());
        late.extend(diff_changes(&take_noting(&mut client)));
    }
    assert!(
        !late
            .iter()
            .any(|c| matches!(c, Change::DiffRows(f) if f.generation == generation)),
        "rows for a watch of revision {before}: {late:?}"
    );
    let shown = text_of(&client.grid);
    assert!(shown.contains("row 001 edited"), "{shown}");
    let diff = page(&client);
    let holes = (0..diff.rows.len().min(20)).filter(|i| diff.rows.row(*i).is_none());
    assert_eq!(
        holes.count(),
        0,
        "what's shown came at the new revision:\n{shown}"
    );
}

/// Sends the command the palette's Review Changes sends, once more.
pub(super) fn ask_for_review(client: &mut StateClient) {
    let replica = &client.state.replica;
    let act = Action::Command("open_diff".into());
    let out = client.state.window.act_on(replica, SHELL, act);
    client.out(out);
}

/// Opening Review never decides anything (codex-review on #134's first slice, 8): a change an
/// agent proposed while the command was on its way still waits for its answer, however often
/// Review is opened and closed, and the window that opens Review is shown it.
#[test]
fn opening_review_in_a_state_window_never_answers_a_proposal() {
    let (_dir, mut core, _) = repo(40, 10);
    let mut client = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    // The person asks as the proposal comes: the window hasn't shown it.
    let (_caller, answer) =
        (core.app_mut()).propose_to(Path::new("long.txt"), "row 000 proposed\n");
    ask_for_review(&mut client);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("row 000 proposed")
    });
    assert_eq!(
        page(&client).head.basis,
        cellix_wire::review::Basis::Proposal
    );
    assert!(answer.try_recv().is_err(), "opening it answered it");
    ask_for_review(&mut client);
    settle(&mut core, &mut [&mut client]);
    assert!(answer.try_recv().is_err(), "opening it again answered it");
    assert!(client.state.window.review.id.is_some(), "it stays open");
    client.key(Key::Esc, false);
    settle(&mut core, &mut [&mut client]);
    assert!(client.state.window.review.id.is_none(), "closed");
    assert!(answer.try_recv().is_err(), "closing it answered it");
}

/// Which window has Review open is that window's own (codex-review, 8): another isn't given
/// the page, nor a frame window the workspace's; opened again it stays; and Esc, or its tab's
/// x, closes it there alone, the file back in front, and late rows don't bring it back.
#[test]
fn review_opens_in_the_window_that_asked_and_closes_there() {
    let (_dir, mut core, _) = repo(60, 15);
    let mut a = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    let mut b = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut a, &mut b]);
    open_review(&mut core, &mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.state.window.review.id.is_none(), "B was given A's page");
    assert!(
        !core.app().frame_review_open(),
        "a frame window was given it"
    );

    ask_for_review(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.review.id.is_some(), "opening closed it");

    open_review(&mut core, &mut b);
    let (pages, first) = (page(&b).rows.revision(), a.state.window.review.id);
    a.key(Key::Esc, false);
    assert!(a.state.window.review.id.is_none(), "closed at once");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.review.id.is_none(), "it came back");
    assert!(first.is_some_and(|id| a.state.replica.diff(id).is_none()));
    assert!(b.state.window.review.id.is_some(), "A's Esc closed B's");
    assert_eq!(page(&b).rows.revision(), pages);

    // Its tab's x, in B.
    let row: String = (0..88)
        .map(|x| b.grid.cell(x, 0).symbol.as_str().to_string())
        .collect();
    let x = row.chars().position(|c| c == '\u{d7}').expect("its x") as f32;
    b.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: x + 0.5,
        y: 0.5,
        mods: Mods::default(),
    });
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.state.window.review.id.is_none(), "{row}");
    // And again, a page of its own.
    open_review(&mut core, &mut a);
    assert_ne!(a.state.window.review.id, first);
}

/// Review opens for a window that reads its page (codex-review, 9): one from before 1.49 that
/// asks is refused, and no Review opens on the server for it.
#[test]
fn a_window_before_1_49_is_refused_review() {
    for (minor, refused) in [(V0_41, true), (47, true), (48, true), (REVIEW_SINCE, false)] {
        let (_dir, mut core, _) = repo(40, 10);
        let mut client = StateClient::attach_at(&mut core, (88, 30), minor);
        settle(&mut core, &mut [&mut client]);
        ask_for_review(&mut client);
        settle(&mut core, &mut [&mut client]);
        let why: Vec<_> = (client.replies.iter())
            .filter_map(|r| r.correction.clone())
            .collect();
        assert_eq!(!why.is_empty(), refused, "{minor}: {why:?}");
        assert!(!core.app().frame_review_open(), "{minor}");
        // Nor one of its own, under its own view.
        assert_eq!(client.state.window.review.id.is_none(), refused, "{minor}");
        let opened = in_its_view(&mut core, |app| app.state_review().is_some());
        assert_eq!(opened, !refused, "{minor}");
    }
}

/// What git's index holds of the file is read once for each state of the index, not once a
/// hunk each time a window asks for rows (codex-review on #134's first slice, 10): it's a git
/// process each time, on the server's own thread.
#[test]
fn a_page_of_100_hunks_reads_gits_index_once() {
    let (_dir, mut core, _) = repo(800, 8);
    let mut client = StateClient::attach_at(&mut core, (88, 24), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    assert_eq!(page(&client).head.hunks.len(), 100);
    core.app_mut().count_index_reads();
    let area = client.state.window.review.area;
    for _ in 0..10 {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 8,
            x: f32::from(area.x + 5),
            y: f32::from(area.y + 5),
            mods: Mods::default(),
        });
        core.step(Instant::now());
        client.take();
    }
    let reads = crate::app::review_state::index_reads();
    assert!(reads <= 1, "{reads} readings for ten watches");
}

/// A batch of rows is counted in bytes with the files' lines beside it, and a line too long
/// to send whole is cut and says how long it is (codex-review, 10): one of many MiB would
/// otherwise pass what a frame may hold, and end the window's connection.
#[test]
fn a_huge_line_in_a_diff_is_cut_and_says_its_length() {
    let (dir, mut core, new) = repo(40, 10);
    let root = dunce::canonicalize(dir.path()).unwrap();
    let long = 4 * state::BATCH_TEXT_MOST;
    let many: String = (0..60)
        .map(|n| format!("{n} {}\n", "y".repeat(60 * 1024)))
        .collect();
    let text = format!("{}\n{many}{new}", "x".repeat(long));
    std::fs::write(root.join("long.txt"), text).unwrap();
    let mut client = StateClient::attach_at(&mut core, (120, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    client.largest = 0;
    ask_for_review(&mut client);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("59 yyy")
            || text_of(&c[0].grid).contains(&format!("{long} bytes"))
    });
    settle(&mut core, &mut [&mut client]);
    let shown = text_of(&client.grid);
    assert!(shown.contains(&format!("{long} bytes")), "{shown}");
    assert!(shown.contains("xxxx"), "its start: {shown}");
    assert!(
        client.largest < state::BATCH_TEXT_MOST + 256 * 1024,
        "a message of {} bytes",
        client.largest
    );
    let rows = &page(&client).rows;
    assert!((0..20).all(|i| rows.row(i).is_some()), "all it shows came");
}

/// A watch gets the rows it looks at: any others it says it needs aren't sent (codex-review,
/// 10).
#[test]
fn a_need_outside_what_a_watch_looks_at_is_passed_over() {
    let (_dir, mut core, _) = repo(400, 8);
    let mut client = StateClient::attach_at(&mut core, (88, 24), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    let generation = page(&client).rows.generation() + 1;
    client.send(&ClientMsg::Watch(Watch {
        id: client.state.window.review.id.unwrap(),
        generation,
        ranges: vec![Lines::new(100, 104)],
        need: vec![Lines::new(90, 102), Lines::new(200, 300)],
        resolution: 0,
        revision: page(&client).rows.revision(),
    }));
    let mut sent = Vec::new();
    for _ in 0..6 {
        core.step(Instant::now());
        while let Some(msg) = client.conn.try_recv() {
            sent.push(msg);
        }
    }
    let rows: Vec<Lines> = (diff_changes(&sent).into_iter())
        .filter_map(|c| match c {
            Change::DiffRows(fill) if fill.generation == generation => Some(fill.lines()),
            _ => None,
        })
        .collect();
    assert_eq!(rows, [Lines::new(100, 102)]);
}

/// A proposal's page says it's one, at every width, with a proposal's buttons and not the
/// working tree's, and the tree's says what it's since: nobody acts on a diff whose basis
/// they can't see (claude-1's ruling on finding 2).
#[test]
fn a_state_window_says_whether_its_diff_is_a_proposal_or_the_working_tree() {
    for width in [40, 88, 140] {
        let (_dir, mut core, _) = repo(40, 10);
        let mut client = StateClient::attach_at(&mut core, (width, 30), REVIEW_SINCE);
        settle(&mut core, &mut [&mut client]);
        open_review(&mut core, &mut client);
        let shown = text_of(&client.grid);
        assert!(shown.contains("since the last commit"), "{width}: {shown}");
        assert!(shown.contains("[Keep]"), "{width}: {shown}");
        let _answer = (core.app_mut()).propose_to(Path::new("long.txt"), "row 000 proposed\n");
        settle_until(&mut core, &mut [&mut client], |c| {
            text_of(&c[0].grid).contains("row 000 proposed")
        });
        let shown = text_of(&client.grid);
        // Its title, or where that has no room for the words, the answers to all of it.
        let whole = (shown.lines()).any(|l| l.contains("ile") && l.contains("[Accept]"));
        assert!(
            shown.contains("a proposed change") || whole,
            "{width}: {shown}"
        );
        assert!(!shown.contains("since the last commit"), "{width}: {shown}");
        assert!(shown.contains("[Accept]"), "{width}: {shown}");
        assert!(!shown.contains("[Keep]"), "{width}: {shown}");
    }
}

/// A Review with nothing to show is a page that says so, with its tab and × (14): opened on
/// a clean folder and as the last change goes, at any width. Closed, it never comes by itself
/// over the person's work when something changes later; open, it shows what changed.
#[test]
fn a_review_with_nothing_to_show_says_so_and_stays_closed_once_closed() {
    for width in [40, 88, 140] {
        let (dir, mut core, new) = repo(40, 10);
        let long = dir.path().join("long.txt");
        git(dir.path(), &["checkout", "-q", "long.txt"]);
        let mut client = StateClient::attach_at(&mut core, (width, 30), REVIEW_SINCE);
        settle(&mut core, &mut [&mut client]);
        ask_for_review(&mut client);
        let empty = |client: &StateClient| {
            let shown = text_of(&client.grid);
            let tabs = shown.lines().next().unwrap_or_default().to_string();
            assert!(client.state.window.review.id.is_some(), "no page: {shown}");
            assert!(shown.contains("No changes to review"), "{width}: {shown}");
            assert!(!shown.contains("Review with"), "{width}: {shown}");
            assert!(tabs.contains("Review") && tabs.contains('\u{d7}'), "{tabs}");
        };
        settle(&mut core, &mut [&mut client]);
        empty(&client);
        // Something changes while it's open: it shows it, and that nothing's left again.
        std::fs::write(&long, &new).unwrap();
        settle_until(&mut core, &mut [&mut client], |c| {
            text_of(&c[0].grid).contains("row 000 changed")
        });
        git(dir.path(), &["checkout", "-q", "long.txt"]);
        settle_until(&mut core, &mut [&mut client], |c| {
            text_of(&c[0].grid).contains("No changes to review")
        });
        empty(&client);
        client.key(Key::Esc, false);
        settle(&mut core, &mut [&mut client]);
        std::fs::write(&long, &new).unwrap();
        let view = core.clients[0].view;
        let end = Instant::now() + Duration::from_secs(4);
        while Instant::now() < end {
            settle(&mut core, &mut [&mut client]);
            assert!(client.state.window.review.id.is_none(), "it came back");
            std::thread::sleep(Duration::from_millis(20));
        }
        let open = (core.app_mut()).with_view(view, |app| app.state_review());
        assert!(open.is_none(), "it goes on being read");
    }
}

/// With nothing to show, the window still says what Review compares with: a turn, by its name.
#[test]
fn a_review_with_nothing_since_a_turn_names_the_turn() {
    let (dir, mut core, _) = repo(40, 10);
    git(dir.path(), &["checkout", "-q", "long.txt"]);
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let commit = String::from_utf8(head.stdout).unwrap();
    let mut client = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    ask_for_review(&mut client);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("Edits since the last commit show up here")
    });
    let view = core.clients[0].view;
    (core.app_mut()).with_view(view, |app| {
        app.state_review_since(commit.trim(), "fix the queue")
    });
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("Edits since \u{201c}fix the queue\u{201d} show up here")
    });
}

/// A folder whose `code.rs` was `old` at its last commit and is `new` now.
fn code_repo(old: &str, new: &str) -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("code.rs"), old).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "base"]);
    std::fs::write(root.join("code.rs"), new).unwrap();
    let app = App::new(root, (100, 30));
    (dir, Core::new(app, None))
}

/// The pieces of the rows held that are coloured as `kind`, the old sides' then the new's.
fn pieces(client: &StateClient, kind: cellix_wire::state::Token) -> [Vec<String>; 2] {
    let diff = page(client);
    let mut out = [Vec::new(), Vec::new()];
    for index in diff.rows.held() {
        let Some((id, Row::Line { left, right, .. })) = diff.rows.row(index) else {
            continue;
        };
        let Some((old, new)) = diff.colours(*id) else {
            continue;
        };
        for (out, (side, runs)) in out.iter_mut().zip([(left, old), (right, new)]) {
            for piece in runs.iter().filter(|r| r.token == kind) {
                let text = &side.as_ref().expect("a side with colours").text;
                out.push(text[piece.start as usize..piece.end as usize].to_string());
            }
        }
    }
    out
}

/// A diff's rows are coloured as code on the state route, each side by its own file, as frames
/// colour them; again as the file changes, a comment put round them included; and nothing is
/// sent twice while nothing changes.
#[test]
fn a_state_window_colours_a_diffs_code_and_again_as_it_changes() {
    use cellix_wire::state::Token as Kind;
    let old = "fn one() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n}\n";
    let new = old.replace("let b = 2", "let \u{e9}b = 22");
    let (dir, mut core) = code_repo(old, &new);
    let mut client = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    ask_for_review(&mut client);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("b = 22") && !pieces(c[0], Kind::Keyword)[1].is_empty()
    });
    let words = ["fn", "let", "let", "let"].map(String::from).to_vec();
    assert_eq!(pieces(&client, Kind::Keyword), [words.clone(), words]);
    let theme = client.state.window.theme;
    let shown = |client: &StateClient, words: &str| {
        let text = text_of(&client.grid);
        let (y, line) = (text.lines().enumerate())
            .find(|(_, line)| line.contains(words))
            .unwrap_or_else(|| panic!("no {words:?}: {text}"));
        let x = line[..line.find(words).unwrap()].chars().count();
        client.grid.cell(x as u16, y as u16).style.fg
    };
    assert_eq!(shown(&client, "let \u{e9}b"), theme.keyword);
    // Nothing more comes while nothing changes.
    for _ in 0..5 {
        core.step(Instant::now());
        let more = diff_changes(&take_noting(&mut client));
        assert!(more.is_empty(), "{more:?}");
    }
    // A comment put round them takes the new side's lines, and the old side keeps its own.
    let commented = (new.replace("    let a", "    /* let a")).replace("c = 3;", "c = 3; */");
    std::fs::write(dir.path().join("code.rs"), commented).unwrap();
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("/* let a") && !pieces(c[0], Kind::Comment)[1].is_empty()
    });
    let [was, now] = pieces(&client, Kind::Keyword);
    assert!(was.iter().any(|w| w == "let"), "{was:?}");
    assert!(!now.iter().any(|w| w == "let"), "{now:?}");
}

/// Rows scrolled away and back are coloured each time they come, and every row held is; a
/// snapshot, which carries no colours, is followed by them.
#[test]
fn a_diffs_colours_come_with_rows_scrolled_to_and_after_a_snapshot() {
    use cellix_wire::state::Token as Kind;
    let line = |n: usize, by: &str| format!("let a{n} = {n}{by};\n");
    let old: String = (0..400).map(|n| line(n, "")).collect();
    let new: String = (0..400)
        .map(|n| line(n, if n % 8 == 0 { "0" } else { "" }))
        .collect();
    let (_dir, mut core) = code_repo(&old, &new);
    let mut client = StateClient::attach_at(&mut core, (88, 24), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    ask_for_review(&mut client);
    let coloured = |client: &StateClient| {
        let diff = page(client);
        let mut lines = 0;
        for index in diff.rows.held() {
            if let Some((id, Row::Line { .. })) = diff.rows.row(index) {
                let runs = diff.colours(*id);
                if runs.is_none_or(|(old, new)| old.is_empty() && new.is_empty()) {
                    return false;
                }
                lines += 1;
            }
        }
        lines > 10
    };
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.review.id.is_some() && coloured(c[0])
    });
    let area = client.state.window.review.area;
    let second = |client: &StateClient| page(client).rows.row(1).map(|(id, _)| *id);
    let before = second(&client);
    assert!(before.is_some());
    for kind in [MouseKind::ScrollDown, MouseKind::ScrollUp] {
        for _ in 0..40 {
            client.input(Input::Mouse {
                kind,
                steps: 4,
                x: f32::from(area.x + area.w / 2),
                y: f32::from(area.y + area.h / 2),
                mods: Mods::default(),
            });
            settle(&mut core, &mut [&mut client]);
            assert!(
                coloured(&client),
                "rows without colours:\n{}",
                text_of(&client.grid)
            );
        }
        // The row went as it was scrolled away, and is the same one back.
        let back = matches!(kind, MouseKind::ScrollUp)
            .then_some(before)
            .flatten();
        assert_eq!(second(&client), back);
    }
    let last_good = client.state.replica.seq;
    client.send(&ClientMsg::Resync(cellix_wire::state::Resync {
        last_good,
        ids: Vec::new(),
    }));
    let mut again = false;
    for _ in 0..6 {
        core.step(Instant::now());
        again |= (take_noting(&mut client).iter())
            .any(|m| matches!(m, ServerMsg::Snapshot(s) if s.seq > last_good));
    }
    assert!(again, "no snapshot came");
    assert!(coloured(&client), "after a snapshot");
    assert!(!pieces(&client, Kind::Keyword)[0].is_empty());
}

/// A line cut for its length is coloured in the place its start was moved to, by no more runs
/// than a card could use, and a file that isn't code is sent no colours.
#[test]
fn a_cut_lines_colours_stand_on_its_words_and_plain_text_has_none() {
    use cellix_wire::state::Token as Kind;
    let old = "let a = 1;\n";
    let long = "let \u{e9} = 1; ".repeat(80 * 1024);
    let (_dir, mut core) = code_repo(old, &format!("{long}\n"));
    let mut client = StateClient::attach_at(&mut core, (120, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    client.largest = 0;
    ask_for_review(&mut client);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("bytes, its start")
            && !pieces(c[0], Kind::Keyword)[1].is_empty()
    });
    let words = &pieces(&client, Kind::Keyword)[1];
    assert!(words.iter().all(|w| w == "let"), "{words:?}");
    assert!((100..=2048).contains(&words.len()), "{}", words.len());
    assert!(client.largest < state::BATCH_TEXT_MOST + 256 * 1024);
    let (_dir, mut core, _) = repo(40, 10);
    let mut client = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    ask_for_review(&mut client);
    let deadline = Instant::now() + Duration::from_secs(60);
    // Its lines have come, and then nothing more for a few steps.
    let (mut lines, mut quiet) = (false, 0);
    while !lines || quiet < 5 {
        core.step(Instant::now());
        let sent = diff_changes(&take_noting(&mut client));
        let colours = |c: &Change| matches!(c, Change::DiffColours { .. });
        assert!(!sent.iter().any(colours), "{sent:?}");
        lines |= sent.iter().any(|c| {
            matches!(c, Change::DiffRows(fill)
                if fill.rows.iter().any(|(_, row)| matches!(row, Row::Line { .. })))
        });
        quiet = if sent.is_empty() { quiet + 1 } else { 0 };
        assert!(Instant::now() < deadline, "no lines came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Colours past what a batch has room for follow in the next ones: each run is counted by what
/// it takes on the wire, names and all, so no batch goes over (codex-review on b539e5502).
#[test]
fn more_colours_than_a_batch_holds_follow_in_the_next_ones() {
    let old = "fn main() {}\n";
    let long = format!("{}\n", "let a = 1; ".repeat(1000));
    let (_dir, mut core) = code_repo(old, &format!("{old}{}", long.repeat(14)));
    let mut client = StateClient::attach_at(&mut core, (120, 40), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    client.largest = 0;
    let before = client.down[0];
    ask_for_review(&mut client);
    let coloured = |client: &StateClient| {
        let diff = page(client);
        (diff.rows.held())
            .filter_map(|index| diff.colours(diff.rows.row(index)?.0))
            .filter(|(_, new)| new.len() >= 2000)
            .count()
    };
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.review.id.is_some() && coloured(c[0]) == 14
    });
    assert!(
        client.down[0] - before > state::BATCH_TEXT_MOST,
        "it fits one"
    );
    assert!(
        client.largest < state::BATCH_TEXT_MOST + 256 * 1024,
        "{} bytes in one batch",
        client.largest
    );
}

/// A small file that changes in place again and again is never watched again, its new rows
/// coming with the edits: what's kept of its colours stays with the rows it has.
#[test]
fn a_file_changed_in_place_keeps_colours_of_its_own_rows_only() {
    use cellix_wire::state::Token as Kind;
    let old = "fn one() {\n    let a = 1;\n    // plain\n    let b = 2;\n}\n";
    let new = |n: usize| old.replace("a = 1", &format!("a = {}", 100 + n));
    let (dir, mut core) = code_repo(old, &new(0));
    let mut client = StateClient::attach_at(&mut core, (88, 30), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    ask_for_review(&mut client);
    for n in 0..8 {
        std::fs::write(dir.path().join("code.rs"), new(n)).unwrap();
        settle_until(&mut core, &mut [&mut client], |c| {
            text_of(&c[0].grid).contains(&format!("a = {}", 100 + n))
                && !pieces(c[0], Kind::Keyword)[1].is_empty()
        });
        let kept = core.clients[0].state.as_ref().unwrap().review.coloured();
        let rows = page(&client).rows.held().count();
        assert!(
            kept <= rows,
            "change {n}: colours of {kept} rows, {rows} held"
        );
    }
}

/// After a change that has the window let go of every row, no colours come before the rows
/// they're of: they were sent at once, for rows it had just dropped, and again after them.
#[test]
fn colours_wait_for_the_rows_after_a_page_is_let_go_of() {
    use cellix_wire::page::Edit;
    let line = |n: usize, by: &str| format!("let a{n} = {n}{by};\n");
    let text = |by: &str| -> String {
        (0..400)
            .map(|n| line(n, if n % 4 == 0 { by } else { "" }))
            .collect()
    };
    let (dir, mut core) = code_repo(&text(""), &text("0"));
    let mut client = StateClient::attach_at(&mut core, (88, 24), REVIEW_SINCE);
    settle(&mut core, &mut [&mut client]);
    ask_for_review(&mut client);
    let any = |client: &StateClient| {
        client.state.window.review.id.is_some()
            && !pieces(client, cellix_wire::state::Token::Keyword)[1].is_empty()
    };
    settle_until(&mut core, &mut [&mut client], |c| any(c[0]));
    std::fs::write(dir.path().join("code.rs"), text("7")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let (mut let_go, mut rows, mut colours) = (false, false, false);
    while !colours {
        core.step(Instant::now());
        for change in diff_changes(&take_noting(&mut client)) {
            match change {
                Change::DiffEdits(e) if e.edits.contains(&Edit::Invalidate) => let_go = true,
                Change::DiffRows(_) if let_go => rows = true,
                Change::DiffColours { .. } if let_go => {
                    assert!(rows, "colours of rows the window let go of");
                    colours = true;
                }
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "{let_go} {rows}");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(any(&client));
}

/// In a window with no room for the sidebar and Review's list, the list has the sidebar's place
/// while Review is up, as on frames: test runs and what to compare with are only there. Ctrl+B
/// brings the sidebar over it, and it's back once Review closes.
#[test]
fn a_state_reviews_list_stands_where_the_sidebar_is_when_both_dont_fit() {
    let (_dir, mut core, _) = repo(4, 4);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.layout().tree.is_some());
    open_review(&mut core, &mut a);
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("CHANGES"), "{}", a.grid.text());
    assert!(a.state.window.layout().tree.is_none());
    a.key(Key::Char('b'), true);
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.layout().tree.is_some());
    a.key(Key::Char('b'), true);
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("CHANGES"), "{}", a.grid.text());
    a.key(Key::Char('b'), true);
    settle(&mut core, &mut [&mut a]);

    // Closed while the list has its place, the sidebar comes back by itself.
    let mut b = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut b]);
    open_review(&mut core, &mut b);
    settle(&mut core, &mut [&mut b]);
    assert!(b.state.window.layout().tree.is_none());
    b.key(Key::Char('w'), true);
    settle(&mut core, &mut [&mut b]);
    assert!(b.state.window.review.id.is_none());
    assert!(b.state.window.layout().tree.is_some());
}

/// Codex leaves a suggestion on the first line.
fn suggest(core: &mut Core, text: &str) {
    let (made, _id) = std::sync::mpsc::channel();
    core.app_mut().serve(cellix_agent::Request::Suggest {
        file: "long.txt".into(),
        line: 1,
        kind: String::new(),
        quote: "row 000 changed".into(),
        text: text.into(),
        author: "Codex".into(),
        made,
    });
}

/// An agent's suggestion turns a side pane that's open to the comments, as on frames. One
/// that's shut stays shut, and a window that comes later isn't turned by an old one.
#[test]
fn an_agents_suggestion_turns_an_open_side_pane_to_the_comments() {
    let (_dir, mut core, _) = repo(4, 4);
    core.app_mut().start_stand_in("Codex", "exec sleep 300");
    let mut a = StateClient::attach(&mut core, (150, 40));
    let mut b = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.state.window.side.bring();
    b.state.window.side.put_away();
    suggest(&mut core, "Say why");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        let heard = |c: &StateClient| {
            (c.state.replica.comments.as_ref()).is_some_and(|shown| shown.threads.len() == 1)
        };
        c.iter().all(|c| heard(c)) && text_of(&c[0].grid).contains("Suggested by Codex")
    });
    assert!(
        a.state.window.side.focused,
        "the keyboard stays in the pane"
    );
    assert!(!b.state.window.side.open);
    let mut c = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a, &mut b, &mut c]);
    assert!(!text_of(&c.grid).contains("Suggested by Codex"));
}

/// Where the cards draw `words`.
fn drawn_at(client: &StateClient, words: &str) -> (u16, u16) {
    (0..client.grid.height())
        .find_map(|y| {
            let row = client.grid.row_text(y);
            let at = row.find(words)?;
            Some((row[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("no {words}:\n{}", client.grid.text()))
}

/// A whole press at a cell.
fn press_at(client: &mut StateClient, x: u16, y: u16) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Mods::default(),
        });
    }
}

/// A press on a line's number in Review asks for a comment there, as on frames, and it stands
/// under its line in every window, on a line taken out under that one. An agent's suggestion
/// stands under its line too, with Keep and Dismiss, and a double press on a line opens the
/// file at it. A comment on a line that has changed since comes back to its prompt.
#[test]
fn a_line_of_a_state_review_takes_a_comment_and_shows_what_was_said_of_it() {
    let (dir, mut core, _) = repo(12, 4);
    let mut a = StateClient::attach(&mut core, (150, 40));
    let mut b = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    open_review(&mut core, &mut a);
    open_review(&mut core, &mut b);
    settle(&mut core, &mut [&mut a, &mut b]);

    // The number of an added line, then of the one it took the place of.
    for (words, said) in [
        ("row 004 changed", "Why this?"),
        ("row 008", "Was it wrong?"),
    ] {
        let (x, y) = drawn_at(&a, words);
        press_at(&mut a, x - 4, y);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(
            text_of(&a.grid).contains("Comment on line"),
            "{}",
            a.grid.text()
        );
        a.typed(said);
        a.key(Key::Enter, false);
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            c.iter().all(|c| text_of(&c.grid).contains(said))
        });
        for client in [&a, &b] {
            let (_, line) = drawn_at(client, words);
            let (_, note) = drawn_at(client, said);
            assert_eq!(note, line + 1, "{}", client.grid.text());
            assert!(client.grid.row_text(note).contains("Your comment"));
        }
    }
    let kept: Vec<_> = (core.app_mut().threads_for_test().iter())
        .map(|t| (t.file.clone(), t.line, t.quote.clone(), t.text.clone()))
        .collect();
    let first = ("long.txt", 5, "row 004 changed", "Why this?");
    let first = (first.0.into(), first.1, first.2.into(), first.3.into());
    assert_eq!(
        kept,
        [first],
        "one on a line that's gone is no thread of the file"
    );

    // What an agent suggests stands there too, and Keep makes it the person's.
    for text in ["Say why", "Or not"] {
        suggest(&mut core, text);
    }
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| text_of(&c.grid).contains("Or not"))
    });
    let press_on = |client: &mut StateClient, row: &str, button: &str| {
        let (_, y) = drawn_at(client, row);
        let text = client.grid.row_text(y);
        let at = text
            .find(button)
            .unwrap_or_else(|| panic!("no {button}: {text}"));
        press_at(client, text[..at].chars().count() as u16 + 1, y);
    };
    press_on(&mut a, "Or not", "Dismiss");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| !text_of(&c.grid).contains("Or not"))
    });
    press_on(&mut b, "Say why", "Keep");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        (c.iter()).all(|c| !text_of(&c.grid).contains("Suggested by"))
    });
    let (_, y) = drawn_at(&a, "Say why");
    assert!(
        a.grid.row_text(y).contains("Your comment"),
        "{}",
        a.grid.text()
    );

    // The line changes while the words are written: they're not lost.
    let (x, y) = drawn_at(&b, "row 000 changed");
    press_at(&mut b, x - 4, y);
    b.typed("Kept words");
    let file = dir.path().join("long.txt");
    let now = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, now.replace("row 000 changed", "row 000 again")).unwrap();
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| text_of(&c.grid).contains("row 000 again"))
    });
    b.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let said = b.state.window.said.as_deref();
    assert_eq!(said, Some("That line changed. Pick it again"));
    assert!(text_of(&b.grid).contains("Kept words"), "{}", b.grid.text());
    b.key(Key::Esc, false);

    // Twice on a line's words opens the file there, in that window alone.
    let (x, y) = drawn_at(&a, "row 004 changed");
    press_at(&mut a, x, y);
    press_at(&mut a, x, y);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active().as_deref() == Some("long.txt")
    });
    assert!(a.state.window.review.id.is_none());
    assert_eq!(a.state.window.panes[0].view().caret.0, 4);
    assert!(b.state.window.review.id.is_some());
}

/// Only the selected diff's rows travel, but the list, count and the file after
/// it belong to the same window and every changed file must be reachable.
#[test]
fn state_review_lists_and_reaches_every_changed_file_in_the_window_that_asked() {
    let (dir, mut core, _) = repo(4, 4);
    for n in 1..=26 {
        std::fs::write(
            dir.path().join(format!("part-{n:02}.txt")),
            format!("changed part {n:02}\n"),
        )
        .unwrap();
    }
    git(dir.path(), &["add", "--", "part-*.txt"]);
    let mut wide = StateClient::attach(&mut core, (160, 19));
    let mut narrow = StateClient::attach(&mut core, (40, 26));
    let mut old = StateClient::attach_at(&mut core, (152, 30), 50);
    settle(&mut core, &mut [&mut wide, &mut narrow, &mut old]);
    for client in [&mut wide, &mut narrow, &mut old] {
        open_review(&mut core, client);
    }
    settle(&mut core, &mut [&mut wide, &mut narrow, &mut old]);
    assert_eq!(old.state.window.review.view.changes.len(), 1);
    assert_eq!(
        wide.state.window.review.view.changes.len(),
        27,
        "{}",
        wide.grid.text()
    );
    // Beside the list the title needs no count, as on frames; the foot has it.
    assert!(!text_of(&wide.grid).contains("1/27"));
    assert!(text_of(&wide.grid).contains("Reviewing 27 files"));
    assert!(text_of(&narrow.grid).contains("1/27"));
    assert!(
        text_of(&narrow.grid).contains("since last commit"),
        "{}",
        narrow.grid.text()
    );
    let mouse = |client: &mut StateClient, kind, x: u16, y: u16, steps| {
        client.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.4,
            y: f32::from(y) + 0.5,
            steps,
            mods: Default::default(),
        });
    };
    let area = wide.state.window.review.area;
    mouse(&mut wide, MouseKind::ScrollDown, area.x + 2, area.y + 4, 20);
    assert_eq!(wide.state.window.review.view.top, 0);
    let y = (0..wide.grid.height())
        .find(|y| wide.grid.row_text(*y).contains("part-26.txt"))
        .unwrap_or_else(|| panic!("{}", wide.grid.text()));
    mouse(&mut wide, MouseKind::Left, area.x + 2, y, 1);
    settle_until(&mut core, &mut [&mut wide, &mut narrow], |c| {
        text_of(&c[0].grid).contains("changed part 26")
    });
    assert_eq!(page(&wide).head.path, "part-26.txt");
    assert_eq!(page(&narrow).head.path, "long.txt");
    let body = narrow.state.window.review.area;
    mouse(&mut narrow, MouseKind::Left, body.right() - 3, body.y, 1);
    settle_until(&mut core, &mut [&mut wide, &mut narrow], |c| {
        text_of(&c[1].grid).contains("changed part 01")
    });
    assert!(text_of(&narrow.grid).contains("2/27"));
    mouse(&mut narrow, MouseKind::Left, body.x + 2, body.y, 1);
    settle_until(&mut core, &mut [&mut wide, &mut narrow], |c| {
        page(c[1]).head.path == "long.txt"
    });
    assert_eq!(page(&wide).head.path, "part-26.txt");
    assert_eq!(page(&old).head.path, "long.txt");
    assert!(wide.replies.is_empty() && narrow.replies.is_empty());

    // Even when the page revision is right, a stale list or an out-of-range
    // row cannot select another file.
    let list = page(&wide).head.files.as_ref().unwrap().revision;
    for (list, index) in [(list + 1, 0), (list, 27)] {
        let id = wide.state.window.review.id.unwrap();
        let mut out =
            wide.state
                .window
                .act_on(&wide.state.replica, id, Action::ReviewFile { list, index });
        let cellix_components::state::Out::Send(cellix_wire::ClientMsg::Act(act)) = &mut out[0]
        else {
            panic!()
        };
        act.revision = page(&wide).rows.revision();
        wide.out(out);
        settle(&mut core, &mut [&mut wide]);
        assert_eq!(
            wide.replies.pop().unwrap().outcome,
            cellix_wire::state::Outcome::Conflict
        );
        assert_eq!(page(&wide).head.path, "part-26.txt");
    }
}

/// Sends `press` on page `id` at `revision` by hand, as a window that checked nothing would,
/// and says how it was answered: None where it was taken.
fn press_by_hand(
    core: &mut Core,
    client: &mut StateClient,
    (id, revision): (u64, u64),
    press: Press,
) -> Option<String> {
    // Use a fresh serial even when the previous successful press had no reply.
    let mut out = client
        .state
        .window
        .act_on(&client.state.replica, id, Action::Review(press));
    let cellix_components::state::Out::Send(ClientMsg::Act(act)) = &mut out[0] else {
        panic!()
    };
    act.revision = revision;
    let serial = act.serial;
    client.out(out);
    settle(core, &mut [client]);
    (client.replies.iter())
        .find(|r| r.serial == serial)
        .map(|r| r.correction.clone().unwrap_or_default())
}

/// The page shown, its revision, and the row of its header `hunk`.
fn header(client: &StateClient, hunk: usize) -> ((u64, u64), u64) {
    let diff = page(client);
    let row = (diff.rows.held())
        .filter_map(|i| diff.rows.row(i))
        .find_map(|(id, row)| matches!(row, Row::Header(h) if *h == hunk).then_some(*id));
    let id = client.state.window.review.id.unwrap();
    ((id, diff.rows.revision()), row.expect("its header held"))
}

fn staged(dir: &tempfile::TempDir) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["diff", "--cached", "--unified=0"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn press_first(client: &mut StateClient, label: &str) {
    press_nth(client, label, 0);
}

fn press_nth(client: &mut StateClient, label: &str, index: usize) {
    let text = text_of(&client.grid);
    let (y, x) = (text.lines().enumerate())
        .filter_map(|(y, line)| Some((y, line[..line.find(label)?].chars().count())))
        .nth(index)
        .unwrap_or_else(|| panic!("no {label}:\n{text}"));
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: x as f32 + 1.5,
        y: y as f32 + 0.5,
        mods: Mods::default(),
    });
}

/// Keep in a state window stages the change pressed and no other, with its wait on, and the
/// card says so. The file stays as it was.
#[test]
fn keep_in_a_state_window_stages_that_change_alone() {
    let (dir, mut core, new) = repo(40, 10);
    core.app_mut().arm_dialogs();
    let mut client =
        StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    settle(&mut core, &mut [&mut client]);
    press_first(&mut client, "[Keep]");
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("Staged")
    });
    let index = staged(&dir);
    assert!(index.contains("+row 000 changed"), "{index}");
    assert_eq!(index.matches("\n@@").count(), 1, "{index}");
    let kept: Vec<bool> = page(&client).head.hunks.iter().map(|h| h.kept).collect();
    assert_eq!(kept, [true, false, false, false]);
    let file = std::fs::read_to_string(dir.path().join("long.txt")).unwrap();
    assert_eq!(file, new);
}

/// A press is on what the window showed: the file changed since, whether or not the window has
/// been told, nothing is staged and it says so (claude-1's ruling: the server decides).
#[test]
fn keep_on_a_diff_that_changed_since_stages_nothing() {
    let (dir, mut core, new) = repo(40, 10);
    let mut client =
        StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    settle(&mut core, &mut [&mut client]);
    let (old, row) = header(&client, 0);
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(
        root.join("long.txt"),
        new.replace("row 000 changed", "row 000 again"),
    )
    .unwrap();
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("row 000 again")
    });
    let keep = |header| Press::Keep { header, ms: 5000 };
    let why = press_by_hand(&mut core, &mut client, old, keep(row));
    assert_eq!(why.as_deref(), Some(crate::app::HUNK_CHANGED));
    // The revision is right and the row isn't one of its headers.
    let (now, _) = header(&client, 0);
    let why = press_by_hand(&mut core, &mut client, now, keep(9_999));
    assert_eq!(why.as_deref(), Some(crate::app::HUNK_CHANGED));
    assert_eq!(staged(&dir), "");
    // As it is now, it's taken.
    let (now, row) = header(&client, 0);
    assert_eq!(press_by_hand(&mut core, &mut client, now, keep(row)), None);
    assert!(staged(&dir).contains("+row 000 again"));
}

/// The server read the change and hasn't told the window: the press names the revision the
/// server last sent, and is refused all the same.
#[test]
fn keep_before_the_window_is_told_of_a_change_stages_nothing() {
    let (dir, mut core, new) = repo(40, 10);
    let mut client =
        StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    settle(&mut core, &mut [&mut client]);
    let (at, row) = header(&client, 0);
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(
        root.join("long.txt"),
        new.replace("row 000 changed", "row 000 again"),
    )
    .unwrap();
    in_its_view(&mut core, |app| {
        app.reread_state_review();
        let (_, rows) = app.state_review().unwrap();
        assert!(format!("{rows:?}").contains("row 000 again"));
    });
    let press = Press::Keep {
        header: row,
        ms: 5000,
    };
    let why = press_by_hand(&mut core, &mut client, at, press);
    assert_eq!(why.as_deref(), Some(crate::app::HUNK_CHANGED));
    assert_eq!(staged(&dir), "");
}

/// A change the window wasn't sent all of can't have been read there, whatever it says.
#[test]
fn keep_on_a_change_not_all_sent_stages_nothing() {
    let old: String = (0..300).map(|n| format!("let a{n} = 0;\n")).collect();
    let (dir, mut core) = code_repo(&old, &old.replace("= 0", "= changed"));
    let mut client =
        StateClient::attach_at(&mut core, (88, 24), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    settle(&mut core, &mut [&mut client]);
    let (at, row) = header(&client, 0);
    let keep = Press::Keep {
        header: row,
        ms: 5000,
    };
    let why = press_by_hand(&mut core, &mut client, at, keep.clone());
    assert!(why.is_some_and(|w| w.contains("Scroll through all")));
    assert_eq!(staged(&dir), "");
    // Scrolled through, all of it was sent, though its first rows were let go of since.
    let area = client.state.window.review.area;
    for _ in 0..400 {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 4,
            x: f32::from(area.x + area.w / 2),
            y: f32::from(area.y + area.h / 2),
            mods: Mods::default(),
        });
        settle(&mut core, &mut [&mut client]);
        if text_of(&client.grid).contains("End of this file's changes.") {
            break;
        }
    }
    assert!(page(&client).rows.row(0).is_none(), "its start let go of");
    assert_eq!(press_by_hand(&mut core, &mut client, at, keep), None);
    assert!(staged(&dir).contains("+let a299 = changed;"));
}

/// A window with Review open on four changes, and its first one's place.
fn reviewing() -> (tempfile::TempDir, Core, StateClient, ((u64, u64), u64)) {
    let (dir, mut core, _) = repo(40, 10);
    core.app_mut().arm_dialogs();
    let mut client =
        StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    settle(&mut core, &mut [&mut client]);
    let first = header(&client, 0);
    (dir, core, client, first)
}

/// Its button hadn't stood there 300 ms, by the window's own word.
#[test]
fn keep_pressed_too_soon_stages_nothing() {
    let (dir, mut core, mut client, (at, row)) = reviewing();
    let keep = |ms| Press::Keep { header: row, ms };
    let why = press_by_hand(&mut core, &mut client, at, keep(299));
    assert!(why.is_some_and(|w| w.contains("just moved there")));
    assert_eq!(staged(&dir), "");
    assert_eq!(press_by_hand(&mut core, &mut client, at, keep(300)), None);
    assert!(staged(&dir).contains("+row 000 changed"));
}

/// What a window may do follows what it last showed: behind Settings, Review takes no press.
#[test]
fn keep_from_behind_another_page_stages_nothing() {
    let (dir, mut core, mut client, (at, row)) = reviewing();
    client.send(&ClientMsg::Command(WireCommand::OpenSettings(
        SettingsScope::Window,
    )));
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.replica.settings.is_some()
    });
    settle(&mut core, &mut [&mut client]);
    let keep = Press::Keep {
        header: row,
        ms: 5000,
    };
    let why = press_by_hand(&mut core, &mut client, at, keep);
    assert!(why.is_some_and(|w| w.contains("isn't in front")));
    assert_eq!(staged(&dir), "");
}

/// Keep is the working tree's: on a proposal it neither stages nor answers.
#[test]
fn keep_on_a_proposal_does_nothing() {
    let (dir, mut core, mut client, _) = reviewing();
    let (_caller, answer) =
        (core.app_mut()).propose_to(Path::new("long.txt"), "row 000 proposed\n");
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("row 000 proposed")
    });
    let (at, row) = header(&client, 0);
    let keep = Press::Keep {
        header: row,
        ms: 5000,
    };
    let why = press_by_hand(&mut core, &mut client, at, keep);
    assert!(why.is_some_and(|w| w.contains("nothing to keep")));
    assert!(answer.try_recv().is_err(), "it answered the proposal");
    assert_eq!(staged(&dir), "");
}

/// A window before 1.52 cannot stage anything, even when it can read the page.
#[test]
fn keep_from_a_window_before_1_52_stages_nothing() {
    let (dir, mut core, _client, (at, row)) = reviewing();
    let mut before = StateClient::attach_at(&mut core, (88, 40), 51);
    settle(&mut core, &mut [&mut before]);
    let keep = Press::Keep {
        header: row,
        ms: 5000,
    };
    let why = press_by_hand(&mut core, &mut before, at, keep);
    assert!(why.is_some_and(|w| w.contains("Not something this server does")));
    assert_eq!(staged(&dir), "");
}

/// A line sent cut was shown to nobody whole, so its change isn't kept by a press here.
#[test]
fn keep_on_a_line_cut_short_stages_nothing() {
    let long = format!("changed {}\n", "x".repeat(100 * 1024));
    let (dir, mut core) = code_repo("one\n", &long);
    let mut client =
        StateClient::attach_at(&mut core, (88, 24), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    settle(&mut core, &mut [&mut client]);
    let (at, row) = header(&client, 0);
    let press = Press::Keep {
        header: row,
        ms: 5000,
    };
    let why = press_by_hand(&mut core, &mut client, at, press);
    assert!(why.is_some_and(|w| w.contains("too long to show whole")));
    assert_eq!(staged(&dir), "");
}

/// Keep is on the exact contents the diff was made from: the file or what's staged of it
/// changed since, and pressed before the server has read it, nothing is staged and it says so,
/// though no row may look any different. The page is then another to press, by its revision
/// (codex-review on Keep, 2).
#[test]
fn keep_is_on_the_very_contents_the_diff_was_made_from() {
    type Change = fn(&Path, &str);
    let content: Change = |root, new| {
        let new = new.replace("row 000 changed", "row 000 again");
        std::fs::write(root.join("long.txt"), new).unwrap();
    };
    let crlf: Change = |root, new| {
        std::fs::write(root.join("long.txt"), new.replacen('\n', "\r\n", 1)).unwrap();
    };
    let no_newline: Change = |root, new| {
        std::fs::write(root.join("long.txt"), new.strip_suffix('\n').unwrap()).unwrap();
    };
    let staged_outside: Change = |root, new| {
        let file = root.join("long.txt");
        std::fs::write(&file, new.replace("row 000 changed", "row 000 staged")).unwrap();
        let git = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["add", "long.txt"])
            .status();
        assert!(git.unwrap().success());
        std::fs::write(&file, new).unwrap();
    };
    for change in [content, crlf, no_newline, staged_outside] {
        let (dir, mut core, mut client, (at, row)) = reviewing();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let new = std::fs::read_to_string(root.join("long.txt")).unwrap();
        change(&root, &new);
        let before = staged(&dir);
        let keep = |header| Press::Keep { header, ms: 5000 };
        let why = press_by_hand(&mut core, &mut client, at, keep(row));
        assert_eq!(why.as_deref(), Some(cellix_review::FILE_CHANGED));
        assert_eq!(staged(&dir), before);
        settle_until(&mut core, &mut [&mut client], |c| {
            page(c[0]).rows.revision() > at.1
        });
        let why = press_by_hand(&mut core, &mut client, at, keep(row));
        assert_eq!(
            why.as_deref(),
            Some(crate::app::HUNK_CHANGED),
            "the old page"
        );
        assert_eq!(staged(&dir), before);
    }
}

/// Keep stages the block it's on and never another that reads the same, pressed again in the
/// same window and in another that still shows it, for a first, a middle and a last block. Two
/// changes kept one after the other are both staged, at their own lines.
#[test]
fn keep_twice_and_from_two_windows_stages_its_own_block_alone() {
    let block = "a\nb\nc\nOLD\nd\ne\nf\n";
    let texts = |n: usize| -> String {
        (0..3)
            .map(|i| match i == n {
                true => block.replace("OLD", "changed"),
                false => block.to_string(),
            })
            .collect()
    };
    let old = block.repeat(3);
    let index =
        |dir: &tempfile::TempDir| cellix_review::index_text(dir.path(), Path::new("code.rs"));
    let keep = |header| Press::Keep { header, ms: 5000 };
    for n in 0..3 {
        let new = texts(n);
        let (dir, mut core) = code_repo(&old, &new);
        let mut one =
            StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
        settle(&mut core, &mut [&mut one]);
        open_review(&mut core, &mut one);
        let mut two =
            StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
        settle(&mut core, &mut [&mut one, &mut two]);
        open_review(&mut core, &mut two);
        settle(&mut core, &mut [&mut one, &mut two]);
        let ((at, row), (other, other_row)) = (header(&one, 0), header(&two, 0));
        for _ in 0..2 {
            press_by_hand(&mut core, &mut one, at, keep(row));
            assert_eq!(index(&dir), new, "block {n}");
        }
        press_by_hand(&mut core, &mut two, other, keep(other_row));
        assert_eq!(index(&dir), new, "block {n}, from the other window");
    }
    let new = texts(0).replacen("OLD", "changed", 1);
    let (dir, mut core) = code_repo(&old, &new);
    let mut one =
        StateClient::attach_at(&mut core, (88, 40), cellix_wire::state::REVIEW_PRESS_SINCE);
    settle(&mut core, &mut [&mut one]);
    open_review(&mut core, &mut one);
    settle(&mut core, &mut [&mut one]);
    let hunks = page(&one).head.hunks.len();
    for hunk in 0..hunks {
        let (at, row) = header(&one, hunk);
        assert_eq!(press_by_hand(&mut core, &mut one, at, keep(row)), None);
    }
    assert_eq!(index(&dir), new);
}

#[test]
fn state_discard_asks_and_undo_belongs_only_to_the_window_that_discarded() {
    let previous = cellix_wire::state::REVIEW_WITH_SINCE - 1;
    for (key, minor) in [
        (false, cellix_wire::MINOR),
        (true, previous),
        (true, cellix_wire::MINOR),
    ] {
        let (dir, mut core, new) = repo(4, 4);
        let file = dir.path().join("long.txt");
        let disk = || std::fs::read_to_string(&file).unwrap();
        if key {
            std::fs::write(dir.path().join("z-note.txt"), "Another change\n").unwrap();
        }
        core.app_mut().arm_dialogs();
        let mut a = StateClient::attach_at(&mut core, (124, 29), minor);
        let mut b = StateClient::attach(&mut core, (88, 24));
        settle(&mut core, &mut [&mut a, &mut b]);
        a.state.replica.minor = minor;
        open_review(&mut core, &mut a);
        open_review(&mut core, &mut b);
        settle(&mut core, &mut [&mut a, &mut b]);
        let both =
            |core: &mut Core, a: &mut StateClient, b: &mut StateClient| settle(core, &mut [a, b]);
        press_first(&mut a, "[Discard]");
        both(&mut core, &mut a, &mut b);
        assert!(
            text_of(&a.grid).contains("Why discard"),
            "{}",
            a.grid.text()
        );
        assert!(!text_of(&b.grid).contains("Why discard"));
        a.typed("cancel this");
        a.key(Key::Esc, false);
        both(&mut core, &mut a, &mut b);
        assert_eq!(disk(), new);
        assert!(!text_of(&a.grid).contains("Why discard"));
        press_first(&mut a, "[Discard]");
        both(&mut core, &mut a, &mut b);
        let out = a
            .state
            .window
            .paste(&mut a.state.replica, "obsolete\nnever enter", &CellMeasure);
        a.out(out);
        both(&mut core, &mut a, &mut b);
        assert_eq!(disk(), new);
        assert!(text_of(&a.grid).contains("obsolete"));
        assert!(!text_of(&a.grid).contains("never enter"));
        a.key(Key::Enter, false);
        both(&mut core, &mut a, &mut b);
        assert_eq!(disk(), new.replace(" changed", ""), "{}", a.grid.text());
        assert!(text_of(&a.grid).contains("Discarded"), "{}", a.grid.text());
        assert!(!text_of(&b.grid).contains("Discarded"));
        assert!(core.app().has_discard_reason("obsolete"));
        if key {
            let left = &a.state.window.review.view.changes;
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].path, Path::new("z-note.txt"));
            assert_eq!(left[0].status, '?');
            // The one remaining file still has working-tree changes. Only a
            // peer that supports choosing a reviewer can offer this action.
            if minor == previous {
                assert!(!text_of(&a.grid).contains("Review with"));
            } else {
                assert!(
                    text_of(&a.grid).contains("Review with"),
                    "{}",
                    a.grid.text()
                );
            }
        } else {
            assert!(
                !text_of(&a.grid).contains("Review with"),
                "{}",
                a.grid.text()
            );
        }
        b.key(Key::Char('z'), true);
        both(&mut core, &mut a, &mut b);
        assert_eq!(disk(), new.replace(" changed", ""));
        if key {
            a.key(Key::Char('z'), true);
        } else {
            press_first(&mut a, "[Undo]");
        }
        both(&mut core, &mut a, &mut b);
        assert_eq!(disk(), new, "{}", a.grid.text());
        assert!(!core.app().has_discard_reason("obsolete"));
        assert_eq!(staged(&dir), "");
    }
}

/// An answer identifies one live question in one window, even while the two
/// pages still show the same file. A later write also invalidates the question.
#[test]
fn state_discard_refuses_another_windows_answer_and_a_changed_file() {
    let (dir, mut core, new) = repo(4, 4);
    let path = dir.path().join("long.txt");
    let mut a = StateClient::attach(&mut core, (124, 29));
    let mut b = StateClient::attach(&mut core, (124, 29));
    settle(&mut core, &mut [&mut a, &mut b]);
    open_review(&mut core, &mut a);
    open_review(&mut core, &mut b);
    settle(&mut core, &mut [&mut a, &mut b]);
    let ask = |core: &mut Core, client: &mut StateClient| {
        let (at, header) = header(client, 0);
        assert_eq!(
            press_by_hand(core, client, at, Press::AskDiscard { header, ms: 5000 }),
            None
        );
        let q = client
            .state
            .replica
            .diff(at.0)
            .unwrap()
            .head
            .asking
            .as_ref()
            .unwrap();
        (at, q.number)
    };
    let (at, number) = ask(&mut core, &mut a);
    let (other, second) = ask(&mut core, &mut b);
    assert_ne!(number, second);
    let answer = || Press::AnswerDiscard {
        number,
        reason: Some("obsolete".into()),
    };
    assert!(press_by_hand(&mut core, &mut b, other, answer()).is_some());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
    let changed = new.replace("row 000 changed", "row 000 again");
    assert_ne!(changed, new);
    std::fs::write(&path, &changed).unwrap();
    assert!(press_by_hand(&mut core, &mut a, at, answer()).is_some());
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients.iter().all(|c| {
            let text = text_of(&c.grid);
            text.contains("row 000 again") && !text.contains("Why discard")
        })
    });
    assert!(press_by_hand(&mut core, &mut a, at, answer()).is_some());
    assert!(!core.app().has_discard_reason("obsolete"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    assert_eq!(staged(&dir), "");
}

#[test]
fn state_review_before_1_53_never_sends_or_accepts_discard() {
    let (dir, mut core, mut client, (at, header)) = reviewing();
    let path = dir.path().join("long.txt");
    let before = std::fs::read(&path).unwrap();
    // reviewing() supplies the older client Hello. Give the replica the
    // older server version too, so both directions are exercised.
    client.state.replica.minor = cellix_wire::state::REVIEW_DISCARD_SINCE - 1;
    press_first(&mut client, "[Discard]");
    assert!(
        client
            .state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("Update the server"))
    );
    let why = press_by_hand(
        &mut core,
        &mut client,
        at,
        Press::AskDiscard { header, ms: 5000 },
    );
    assert!(why.is_some_and(|w| w.contains("Not something this server does")));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// Decide the individual hunks in both orders.
/// The reply is the text the caller should write. Neither the file nor the index
/// is written by the state window.
#[test]
fn state_proposal_answers_once_with_only_the_hunks_the_person_accepted() {
    for accept_first in [true, false] {
        let (dir, mut core, tree) = repo(18, 18);
        let mut client = StateClient::attach(&mut core, (124, 40));
        core.app_mut().arm_dialogs();
        settle(&mut core, &mut [&mut client]);
        open_review(&mut core, &mut client);
        let chosen = tree.replace("row 001", "row 001 proposed");
        let all = chosen.replace("row 016", "row 016 proposed");
        let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &all);
        settle_until(&mut core, &mut [&mut client], |c| {
            text_of(&c[0].grid).contains("row 016 proposed")
        });
        settle(&mut core, &mut [&mut client]);
        assert_eq!(page(&client).head.hunks.len(), 2);
        // The title's pair, which answers the whole of it, comes before the cards' own.
        if accept_first {
            press_nth(&mut client, "[Accept]", 1);
        } else {
            press_nth(&mut client, "[Reject]", 2);
        }
        settle(&mut core, &mut [&mut client]);
        assert!(reply.try_recv().is_err());
        if accept_first {
            assert!(
                text_of(&client.grid).contains("Accepted"),
                "{}",
                client.grid.text()
            );
            press_nth(&mut client, "[Reject]", 1);
        } else {
            assert_eq!(page(&client).head.hunks.len(), 1);
            press_nth(&mut client, "[Accept]", 1);
        }
        settle(&mut core, &mut [&mut client]);
        assert_eq!(
            reply.try_recv().unwrap(),
            vec!["FILE_SAVED".to_string(), chosen]
        );
        assert!(reply.try_recv().is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
            tree
        );
        assert_eq!(staged(&dir), "");
    }
}

/// Accept and Reject Proposed Change, from the palette: the page opens where it isn't what the
/// window shows, all of it is read before it's accepted, and the answer is less what was
/// rejected already, as on frames.
#[test]
fn a_state_window_answers_a_whole_proposal_from_the_palette() {
    let by_name = |core: &mut Core, client: &mut StateClient, title: &str| {
        client.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
        client.typed(title);
        client.draw();
        client.key(Key::Enter, false);
        settle(core, &mut [client]);
    };
    for accept in [true, false] {
        let (dir, mut core, tree) = repo(60, 30);
        let mut client = StateClient::attach(&mut core, (124, 24));
        core.app_mut().arm_dialogs();
        settle(&mut core, &mut [&mut client]);
        let title = if accept {
            "Agent: Accept Proposed Change"
        } else {
            "Agent: Reject Proposed Change"
        };
        by_name(&mut core, &mut client, title);
        let none = "No proposed change is waiting";
        assert!(
            text_of(&client.grid).contains(none),
            "{}",
            client.grid.text()
        );
        let all = (1..=60).fold(tree.clone(), |text, n| {
            let row = format!("row {n:03}");
            text.replace(&row, &format!("{row} proposed"))
        });
        let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &all);
        settle(&mut core, &mut [&mut client]);
        by_name(&mut core, &mut client, title);
        settle_until(&mut core, &mut [&mut client], |c| {
            text_of(&c[0].grid).contains("row 001 proposed")
        });
        assert!(reply.try_recv().is_err(), "it opens to be read first");
        std::thread::sleep(Duration::from_millis(700));
        if accept {
            by_name(&mut core, &mut client, title);
            let why = "Scroll through all of the change first";
            assert!(
                text_of(&client.grid).contains(why),
                "{}",
                client.grid.text()
            );
            // What the server says of the change itself may come after the press.
            let said = core.app().said_count().1;
            assert_eq!(said, cellix_components::foot::PROPOSING);
            core.clients[0].state.as_mut().unwrap().tell(said);
            core.stale_all();
            settle(&mut core, &mut [&mut client]);
            let text = text_of(&client.grid);
            assert!(text.contains(why), "{text}");
            assert!(reply.try_recv().is_err());
            let area = client.state.window.review.area;
            for _ in 0..60 {
                client.input(Input::Mouse {
                    kind: MouseKind::ScrollDown,
                    x: f32::from(area.right()) - 20.5,
                    y: f32::from(area.y) + 5.5,
                    steps: 1,
                    mods: Mods::default(),
                });
                settle(&mut core, &mut [&mut client]);
            }
        }
        by_name(&mut core, &mut client, title);
        let answer = reply.try_recv().unwrap_or_else(|_| {
            panic!("{accept}: {}", client.grid.text());
        });
        if accept {
            assert_eq!(answer, vec!["FILE_SAVED".to_string(), all]);
        } else {
            assert_eq!(answer[0], "DIFF_REJECTED");
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
            tree
        );
    }
}

/// The revision changes even when every displayed byte is identical. Try a press
/// before and after the replacement has been sent to the window.
#[test]
fn state_proposal_never_answers_a_replacement_with_the_same_path_and_text() {
    let (dir, mut core, tree) = repo(4, 4);
    let mut client = StateClient::attach(&mut core, (124, 29));
    core.app_mut().arm_dialogs();
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    let text = tree.replace("row 001", "row 001 proposed");
    let file = Path::new("long.txt");
    let (first, _) = core.app_mut().propose_to(file, &text);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("row 001 proposed")
    });
    let (at, row) = header(&client, 0);
    let decide = |ms| Press::DecideHunk {
        header: row,
        ms,
        accept: true,
    };
    drop(first);
    let (_next, reply) = core.app_mut().propose_to(file, &text);
    for _ in 0..2 {
        let why = press_by_hand(&mut core, &mut client, at, decide(5000));
        assert_eq!(why.as_deref(), Some(crate::app::HUNK_CHANGED));
        assert!(reply.try_recv().is_err());
    }
    let (now, new_row) = header(&client, 0);
    assert_ne!(now, at);
    assert_eq!(row, new_row);
    assert!(press_by_hand(&mut core, &mut client, now, decide(0)).is_some());
    assert!(reply.try_recv().is_err());
    settle(&mut core, &mut [&mut client]);
    press_nth(&mut client, "[Reject]", 1);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(reply.try_recv().unwrap()[0], "DIFF_REJECTED");
    assert_eq!(
        std::fs::read_to_string(dir.path().join(file)).unwrap(),
        tree
    );
    assert_eq!(staged(&dir), "");
}

#[test]
fn state_proposal_requires_both_peers_and_never_acts_on_a_working_tree_hunk() {
    let (dir, mut core, tree) = repo(4, 4);
    let mut current = StateClient::attach(&mut core, (124, 29));
    let before = cellix_wire::state::REVIEW_DECIDE_SINCE - 1;
    let mut old = StateClient::attach_at(&mut core, (124, 29), before);
    settle(&mut core, &mut [&mut current, &mut old]);
    open_review(&mut core, &mut current);
    open_review(&mut core, &mut old);
    let (at, row) = header(&current, 0);
    let press = |header| Press::DecideHunk {
        header,
        ms: 5000,
        accept: false,
    };
    assert!(press_by_hand(&mut core, &mut current, at, press(row)).is_some());
    let text = tree.replace("row 001", "row 001 proposed");
    let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &text);
    settle_until(&mut core, &mut [&mut current, &mut old], |c| {
        c.iter()
            .all(|w| text_of(&w.grid).contains("row 001 proposed"))
    });
    old.state.replica.minor = before;
    press_nth(&mut old, "[Accept]", 1);
    assert!(
        old.state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("Update the server"))
    );
    let (at, row) = header(&old, 0);
    assert!(
        press_by_hand(&mut core, &mut old, at, press(row))
            .is_some_and(|w| w.contains("Not something this server does"))
    );
    assert!(reply.try_recv().is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        tree
    );
    assert_eq!(staged(&dir), "");
}

/// The window must have presented all the lines and the server must have sent
/// them all. A press from a page now behind Settings is never a decision.
#[test]
fn state_proposal_waits_for_the_whole_hunk_in_the_foreground() {
    let (dir, mut core, tree) = repo(300, 300);
    let mut client = StateClient::attach(&mut core, (124, 24));
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    let text = tree.replace("row ", "proposed row ");
    let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &text);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("proposed row 000")
    });
    settle(&mut core, &mut [&mut client]);
    let (at, row) = header(&client, 0);
    for (accept, label) in [(true, "Accept"), (false, "Reject")] {
        press_nth(&mut client, &format!("[{label}]"), 1);
        let why = client.state.window.said.as_deref().unwrap_or_default();
        assert!(why.contains("Scroll") && why.contains(label), "{why}");
        let decide = Press::DecideHunk {
            header: row,
            ms: 5000,
            accept,
        };
        let why = press_by_hand(&mut core, &mut client, at, decide);
        assert!(why.is_some_and(|s| s.contains("Scroll through all")));
    }
    client.send(&ClientMsg::Command(WireCommand::OpenSettings(
        SettingsScope::Window,
    )));
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.replica.settings.is_some()
    });
    let decide = Press::DecideHunk {
        header: row,
        ms: 5000,
        accept: true,
    };
    let why = press_by_hand(&mut core, &mut client, at, decide);
    assert!(why.is_some_and(|w| w.contains("isn't in front")));
    assert!(reply.try_recv().is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        tree
    );
    assert_eq!(staged(&dir), "");
}

/// The right end of one changed line may be several screens away. The window
/// must show the end before it can return that line to the program.
#[test]
fn state_proposal_waits_for_the_last_wrapped_line_of_changed_code() {
    let (dir, mut core, tree) = repo(4, 4);
    let mut client = StateClient::attach(&mut core, (64, 18));
    settle(&mut core, &mut [&mut client]);
    open_review(&mut core, &mut client);
    let new = format!("start {}\t界e\u{301} finish", "part ".repeat(295));
    let text = tree.replace("row 001", &new);
    let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &text);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("start part")
    });
    settle(&mut core, &mut [&mut client]);
    assert!(!text_of(&client.grid).contains("finish"));
    press_nth(&mut client, "[Accept]", 1);
    settle(&mut core, &mut [&mut client]);
    assert!(
        reply.try_recv().is_err(),
        "accepted text beyond the right edge"
    );
    let area = client.state.window.review.area;
    let wheel = |kind| Input::Mouse {
        kind,
        steps: 1,
        x: f32::from(area.x + area.w / 2),
        y: f32::from(area.y + area.h / 2),
        mods: Mods::default(),
    };
    for _ in 0..32 {
        // The unchanged context after the edited line also belongs to this hunk.
        if text_of(&client.grid).contains("End of proposed changes.") {
            break;
        }
        client.input(wheel(MouseKind::ScrollDown));
        settle(&mut core, &mut [&mut client]);
    }
    assert!(
        text_of(&client.grid).contains("finish"),
        "{}",
        client.grid.text()
    );
    for _ in 0..32 {
        if client.state.window.review.view.top == 0 {
            break;
        }
        client.input(wheel(MouseKind::ScrollUp));
        settle(&mut core, &mut [&mut client]);
    }
    press_nth(&mut client, "[Accept]", 1);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        reply.try_recv().unwrap(),
        vec!["FILE_SAVED".to_string(), text]
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        tree
    );
}

#[test]
fn the_state_review_menu_opens_integrations_in_its_own_window() {
    let (_dir, mut core, _) = repo(15, 5);
    core.app_mut().review_test_agents(&["gemini"]);
    let mut a = StateClient::attach(&mut core, (150, 40));
    let mut b = StateClient::attach_at(
        &mut core,
        (150, 40),
        cellix_wire::state::REVIEW_WITH_SINCE - 1,
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    // The old Hello limits what the server sends. Model an old server here too.
    b.state.replica.minor = cellix_wire::state::REVIEW_WITH_SINCE - 1;
    open_review(&mut core, &mut b);
    assert!(!text_of(&b.grid).contains("Review with"));
    open_review(&mut core, &mut a);
    press_word(&mut a, "Review with");
    settle(&mut core, &mut [&mut a, &mut b]);
    let shown = text_of(&a.grid);
    assert!(
        shown.contains("Codex") && shown.contains("Set up more") && !shown.contains("Gemini"),
        "{shown}"
    );
    assert!(b.state.window.menu.is_none());
    press_word(&mut a, "Set up more");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.state.window.settings_area().is_some(),
        "{}",
        a.grid.text()
    );
    assert!(text_of(&a.grid).contains("Integrations"));
    assert!(
        text_of(&a.grid).contains("Your agents") && text_of(&a.grid).contains("Gemini"),
        "{}",
        a.grid.text()
    );
    assert!(b.state.window.settings_area().is_none());
    assert!(text_of(&b.grid).contains("changed"));
}

#[test]
fn a_state_reviewer_disabled_after_the_menu_opened_cannot_start() {
    let (_dir, mut core, _) = repo(15, 5);
    core.app_mut().review_test_agents(&[]);
    core.app_mut()
        .stand_in_for_agents("cellix-test-missing-reviewer");
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    open_review(&mut core, &mut a);
    press_word(&mut a, "Review with");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.menu.is_none());
    press_word(&mut a, "Review with");
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("Codex"), "{}", a.grid.text());
    core.app_mut().review_test_agents(&["codex"]);
    press_word(&mut a, "Codex");
    settle(&mut core, &mut [&mut a]);
    assert!(
        text_of(&a.grid).contains("no longer available"),
        "{}",
        a.grid.text()
    );
    assert!(!a.state.window.side.focused);
    press_word(&mut a, "Review with");
    settle(&mut core, &mut [&mut a]);
    let shown = text_of(&a.grid);
    assert!(
        !shown.contains("Codex") && shown.contains("Gemini"),
        "{shown}"
    );
}

#[cfg(unix)]
#[test]
fn the_state_palette_starts_only_the_reviewer_picked_by_this_window() {
    let (_dir, mut core, _) = repo(15, 5);
    let aside = tempfile::tempdir().unwrap();
    let stand_in = aside.path().join("reviewer");
    crate::test_program::write_program(
        &stand_in,
        "#!/bin/sh\necho REVIEW_AGENT_STARTED\nexec cat\n",
    )
    .unwrap();
    core.app_mut()
        .stand_in_for_agents(&stand_in.display().to_string());
    core.app_mut().review_test_agents(&[]);
    let mut a = StateClient::attach(&mut core, (150, 40));
    let mut b = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("Agent: Review Changes with");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.input(Input::Key {
        key: Key::Enter,
        mods: Mods::default(),
        repeat: true,
    });
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        text_of(&a.grid).contains("Set up more"),
        "{}",
        a.grid.text()
    );
    assert!(b.state.window.review.id.is_none());
    press_word(&mut a, "Codex");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        text_of(&c[0].grid).contains("REVIEW_AGENT_STARTED")
    });
    assert!(a.state.window.side.focused);
    assert!(!b.state.window.side.focused);
    assert!(b.state.window.review.id.is_none());
}

/// An agent's change opens over the file by itself in a state window, as on frames, for the
/// agent waits. Put aside with Esc it stays there, behind Settings it waits for that to close,
/// and the page goes once the change is answered.
#[test]
fn an_agents_change_opens_by_itself_in_a_state_window() {
    let (_dir, mut core, tree) = repo(18, 18);
    let mut a = StateClient::attach(&mut core, (124, 40));
    core.app_mut().arm_dialogs();
    settle(&mut core, &mut [&mut a]);
    let first = tree.replace("row 001", "row 001 proposed");
    let (caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &first);
    core.stale_all();
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("row 001 proposed")
    });
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.state.window.review.id.is_none(),
        "put aside, it came back"
    );
    assert!(reply.try_recv().is_err(), "putting it aside answered it");

    // Its agent asks no more, so the next is the one that waits.
    drop(caller);
    settle(&mut core, &mut [&mut a]);
    let act = Action::Command("open_settings".into());
    let out = a.state.window.act_on(&a.state.replica, SHELL, act);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    let second = tree.replace("row 001", "row 001 again");
    let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &second);
    core.stale_all();
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.review.id.is_none(), "over Settings");
    a.key(Key::Esc, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("row 001 again")
    });
    settle(&mut core, &mut [&mut a]);
    press_first(&mut a, "[Accept]");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.window.review.id.is_none()
    });
    assert_eq!(reply.try_recv().unwrap()[0], "FILE_SAVED");
}

/// The title's Reject asks why, as on frames: Esc keeps the change, and Enter rejects it with
/// the reason left for the agent.
#[test]
fn reject_on_a_proposals_title_asks_why_in_a_state_window() {
    let (dir, mut core, tree) = repo(18, 18);
    let mut client = StateClient::attach(&mut core, (124, 40));
    core.app_mut().arm_dialogs();
    settle(&mut core, &mut [&mut client]);
    let all = tree.replace("row 001", "row 001 proposed");
    let (_caller, reply) = core.app_mut().propose_to(Path::new("long.txt"), &all);
    core.stale_all();
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("row 001 proposed")
    });
    std::thread::sleep(Duration::from_millis(700));
    client.draw();
    let asks = "Why reject it? Enter rejects, Esc keeps it";
    for esc in [true, false] {
        press_first(&mut client, "[Reject]");
        settle(&mut core, &mut [&mut client]);
        let text = text_of(&client.grid);
        assert!(text.contains(asks), "{text}");
        assert!(reply.try_recv().is_err(), "it asks first");
        client.typed("it drops a row");
        client.draw();
        client.key(if esc { Key::Esc } else { Key::Enter }, false);
        settle(&mut core, &mut [&mut client]);
        assert!(!text_of(&client.grid).contains(asks));
        if esc {
            assert!(reply.try_recv().is_err(), "Esc keeps it");
        }
    }
    assert_eq!(reply.try_recv().unwrap()[0], "DIFF_REJECTED");
    let left = core.app_mut().queued_comments();
    assert!(
        left.iter()
            .any(|c| c.text.contains("I rejected this change: it drops a row")),
        "{left:?}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        tree
    );
}

/// The agent takes its change back while the person types why they reject it: the words go to
/// that window's clipboard and the bar says so, as on frames, and the next change starts empty.
#[test]
fn words_typed_to_reject_a_withdrawn_change_go_to_a_state_windows_clipboard() {
    let (_dir, mut core, tree) = repo(18, 18);
    let mut a = StateClient::attach(&mut core, (124, 40));
    let mut b = StateClient::attach(&mut core, (124, 40));
    core.app_mut().arm_dialogs();
    settle(&mut core, &mut [&mut a, &mut b]);
    let asks = "Why reject it? Enter rejects, Esc keeps it";
    for (typed, next) in [("too much", false), ("", false), ("too little", true)] {
        let all = tree.replace("row 001", "row 001 proposed");
        let (caller, _reply) = core.app_mut().propose_to(Path::new("long.txt"), &all);
        core.stale_all();
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            text_of(&c[0].grid).contains("row 001 proposed")
        });
        std::thread::sleep(Duration::from_millis(700));
        a.draw();
        press_first(&mut a, "[Reject]");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(text_of(&a.grid).contains(asks), "{}", text_of(&a.grid));
        if !typed.is_empty() {
            a.typed(typed);
        }
        a.draw();
        // Another is waiting behind it, so the next one's page takes its place at once.
        let behind = next.then(|| {
            let other = tree.replace("row 002", "row 002 proposed");
            core.app_mut().propose_to(Path::new("long.txt"), &other)
        });
        drop(caller);
        core.app_mut().drop_left_changes();
        core.stale_all();
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            !text_of(&c[0].grid).contains("row 001 proposed")
        });
        let said = "What you typed is on the clipboard";
        let copied = std::mem::take(&mut a.copied);
        if typed.is_empty() {
            assert!(copied.is_empty(), "{copied:?}");
            assert!(!text_of(&a.grid).contains(said));
        } else {
            assert_eq!(copied, [typed]);
            assert!(text_of(&a.grid).contains(said), "{}", text_of(&a.grid));
        }
        assert!(b.copied.is_empty(), "only the window that typed them");
        if behind.is_some() {
            assert!(!text_of(&a.grid).contains(asks));
            std::thread::sleep(Duration::from_millis(700));
            a.draw();
            press_first(&mut a, "[Reject]");
            settle(&mut core, &mut [&mut a, &mut b]);
            let text = text_of(&a.grid);
            assert!(text.contains(asks) && !text.contains(typed), "{text}");
        }
    }
}

/// A proposed change put aside, or behind Settings, is said to wait, shorter where the bar has
/// little room, and a press on the words or Ctrl+G shows it: the agent waits for the answer.
#[test]
fn a_change_put_aside_is_said_to_wait_in_a_state_window() {
    use cellix_components::foot::{CHANGE_WAITS, CHANGE_WAITS_SHORT, PROPOSING};
    for (width, words) in [
        (150, "A proposed change waits · Ctrl+G shows it"),
        (74, CHANGE_WAITS),
        (38, CHANGE_WAITS_SHORT),
    ] {
        let (dir, mut core) = core_with(&[("a.rs", "one\ntwo\n")]);
        let mut a = StateClient::attach(&mut core, (width, 36));
        settle(&mut core, &mut [&mut a]);
        let _answer = (core.app_mut()).propose_to(&dir.path().join("a.rs"), "one\nthree\n");
        core.stale_all();
        settle(&mut core, &mut [&mut a]);
        let shown = |a: &StateClient| a.grid.text().contains("End of proposed changes");
        let foot = |a: &StateClient| a.grid.row_text(35);
        assert!(shown(&a), "{}", a.grid.text());
        assert!(!foot(&a).contains(CHANGE_WAITS_SHORT), "{}", foot(&a));
        a.key(Key::Esc, false);
        settle(&mut core, &mut [&mut a]);
        assert!(!shown(&a), "{}", a.grid.text());
        assert!(foot(&a).contains(words), "{width}: {}", foot(&a));
        assert!(!foot(&a).contains(PROPOSING), "{width}: {}", foot(&a));
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, Command::OpenSettings, &*a.measure);
        a.out(out.unwrap());
        settle(&mut core, &mut [&mut a]);
        // With no caret's place beside it a longer wording may fit.
        let waits = "hange waits";
        assert!(foot(&a).contains(waits), "over Settings: {}", foot(&a));
        press_word(&mut a, waits);
        settle(&mut core, &mut [&mut a]);
        assert!(shown(&a), "{width}: a press shows it: {}", a.grid.text());
        // Once more over Settings, by its key.
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, Command::OpenSettings, &*a.measure);
        a.out(out.unwrap());
        settle(&mut core, &mut [&mut a]);
        assert!(!shown(&a) && foot(&a).contains(waits), "{}", foot(&a));
        a.key(Key::Char('g'), true);
        settle(&mut core, &mut [&mut a]);
        assert!(
            shown(&a),
            "{width}: its key over Settings: {}",
            a.grid.text()
        );
        a.key(Key::Esc, false);
        settle(&mut core, &mut [&mut a]);
        a.key(Key::Char('g'), true);
        settle(&mut core, &mut [&mut a]);
        assert!(shown(&a), "{width}: its key shows it");
    }
}

/// Ctrl+F in Review looks through all its page holds, as on frames, past the rows in view: it
/// counts, scrolls to each match and marks it, and Esc closes the bar and not Review.
#[test]
fn find_in_a_state_window_looks_through_review() {
    for size in [(130, 30), (74, 24)] {
        let (_dir, mut core, _new) = repo(200, 40);
        let mut a = StateClient::attach(&mut core, size);
        settle(&mut core, &mut [&mut a]);
        open_review(&mut core, &mut a);
        settle(&mut core, &mut [&mut a]);
        a.key(Key::Char('f'), true);
        a.typed("changed");
        settle(&mut core, &mut [&mut a]);
        assert!(a.grid.text().contains("1 of 5"), "{}", a.grid.text());
        let marked = |a: &StateClient| {
            let blue = a.state.window.theme.current_match();
            (0..a.grid.height())
                .find(|&y| (0..a.grid.width()).any(|x| a.grid.cell(x, y).style.bg == blue))
        };
        let mut seen = Vec::new();
        for n in 1..=5 {
            let text = a.grid.text();
            assert!(text.contains(&format!("{n} of 5")), "{text}");
            let row = marked(&a).unwrap_or_else(|| panic!("{n} isn't marked: {text}"));
            let row = a.grid.row_text(row);
            assert!(row.contains("changed"), "{row}");
            seen.push(row);
            a.key(Key::Enter, false);
            settle(&mut core, &mut [&mut a]);
        }
        seen.dedup();
        assert_eq!(seen.len(), 5, "each its own: {seen:?}");
        assert!(a.grid.text().contains("1 of 5"), "round to the first");
        a.key(Key::Esc, false);
        settle(&mut core, &mut [&mut a]);
        assert!(!a.grid.text().contains("1 of 5"));
        assert!(a.state.window.review.id.is_some(), "Review stays");
        assert!(marked(&a).is_none());
    }
}

/// Commit takes what this window's Review showed as staged, or nothing (#193): another file
/// staged in its place since, by an agent say, isn't asked about, and the next press, with the
/// list read again, is. Once every change is kept the page says the file is staged.
#[test]
fn commit_in_a_state_windows_review_refuses_what_was_staged_since_it_was_shown() {
    let (dir, mut core, tree) = repo(18, 18);
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    open_review(&mut core, &mut a);
    press_first(&mut a, "[Keep]");
    settle_until(&mut core, &mut [&mut a], |c| {
        let text = text_of(&c[0].grid);
        text.contains("Commit · 1 staged") && text.contains("This file is staged")
    });
    let staged = || cellix_review::index_text(dir.path(), Path::new("long.txt"));
    assert_eq!(staged(), tree);
    press_first(&mut a, "[Commit · 1 staged]");
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("Commit message")
    });
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);

    git(dir.path(), &["reset", "-q", "--", "long.txt"]);
    std::fs::write(dir.path().join("other.txt"), "theirs\n").unwrap();
    git(dir.path(), &["add", "other.txt"]);
    press_first(&mut a, "[Commit · 1 staged]");
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("changed since Review showed it")
    });
    assert!(!text_of(&a.grid).contains("Commit message"));
    settle_until(&mut core, &mut [&mut a], |c| {
        // Read again, the file has its Keep back.
        text_of(&c[0].grid).contains("[Keep]")
    });
    press_first(&mut a, "[Commit · 1 staged]");
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("Commit message")
    });
}
