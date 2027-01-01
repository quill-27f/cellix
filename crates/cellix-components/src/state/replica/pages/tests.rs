use cellix_wire::page::{Edit, Edits, Fill, Head};
use cellix_wire::review::{Basis, DiffHead, Row, RowKind, Side};
use cellix_wire::state::{Change, Delta, Lines, Object, Run, Snapshot, Start, Token, VERSION};

use crate::state::replica::{Problem, Replica};

const PAGE: u64 = 40;

fn start() -> Replica {
    Replica::new(&Start {
        version: VERSION,
        epoch: 4,
        kinds: vec!["Shell".into(), "Diff".into()],
        minor: 47,
    })
}

fn of() -> DiffHead {
    DiffHead {
        files: None,
        around: None,
        said: None,
        asking: None,
        undo: None,
        carried: true,
        path: "src/lib.rs".into(),
        basis: Basis::Tree,
        title: String::new(),
        hunks: Vec::new(),
        new_lines: 10,
        drawn: 10,
    }
}

fn head(revision: u64, rows: u32) -> Box<Head<DiffHead>> {
    Box::new(Head {
        id: PAGE,
        revision,
        rows,
        of: of(),
    })
}

fn line(n: usize) -> Row {
    Row::Line {
        left: None,
        right: Some(Side {
            number: n,
            text: format!("line {n}"),
            changed: Vec::new(),
            moved: false,
        }),
        kind: RowKind::Added,
    }
}

/// Rows `from..to` at `revision`, row `n`'s identity `n + 100 * revision`, made after the
/// snapshot at batch 1 that `offered` starts from.
fn rows(revision: u64, generation: u32, from: u32, to: u32) -> Change {
    Change::DiffRows(Fill {
        id: PAGE,
        revision,
        generation,
        reset: 1,
        first: from,
        rows: (from..to)
            .map(|n| (u64::from(n) + 100 * revision, line(n as usize + 1)))
            .collect(),
    })
}

fn delta(base: u64, changes: Vec<Change>) -> Delta {
    Delta {
        epoch: 4,
        base,
        seq: base + 1,
        through: 0,
        changes,
    }
}

fn shown(replica: &Replica) -> Vec<Option<String>> {
    let rows = &replica.diff(PAGE).unwrap().rows;
    (0..rows.len())
        .map(|i| match rows.row(i) {
            Some((_, Row::Line { right: Some(s), .. })) => Some(s.text.clone()),
            Some(_) => Some("?".into()),
            None => None,
        })
        .collect()
}

/// A replica offered a page of `n` rows at revision 1, at batch 2.
fn offered(n: u32) -> Replica {
    let mut replica = start();
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![Object::Shell(Box::default())],
            through: 0,
        })
        .unwrap();
    let applied = replica
        .delta(delta(1, vec![Change::DiffHead(head(1, n))]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.pages, [PAGE]);
    replica
}

#[test]
fn an_offered_page_is_watched_by_rows_at_its_revision_and_fills() {
    let mut replica = offered(6);
    assert_eq!(shown(&replica), [None, None, None, None, None, None]);
    let watch = replica.watch_diff(PAGE, vec![Lines::new(0, 4)]).unwrap();
    assert_eq!(watch.revision, 1, "the revision its rows count at");
    assert_eq!(watch.need, [Lines::new(0, 4)]);
    let generation = watch.generation;
    let applied = replica
        .delta(delta(2, vec![rows(1, generation, 0, 4)]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.pages, [PAGE]);
    assert!(applied.dropped.is_empty());
    assert_eq!(
        shown(&replica)[..5],
        [
            Some("line 1".into()),
            Some("line 2".into()),
            Some("line 3".into()),
            Some("line 4".into()),
            None
        ]
    );
    // A page's watch counts on from the one count its object has, as documents' do.
    let again = replica.watch_diff(PAGE, vec![Lines::new(2, 6)]).unwrap();
    assert_eq!(again.generation, generation + 1);
    assert_eq!(again.need, [Lines::new(4, 6)]);
    assert!(
        replica.watch_diff(41, vec![Lines::new(0, 1)]).is_none(),
        "no head, no watch"
    );
}

#[test]
fn a_batch_with_a_bad_fill_changes_nothing_of_the_page() {
    let mut replica = offered(4);
    let generation = replica
        .watch_diff(PAGE, vec![Lines::new(0, 4)])
        .unwrap()
        .generation;
    let edits = Change::DiffEdits(Box::new(Edits {
        from: 1,
        edits: vec![Edit::Truncate { rows: 2 }],
        head: *head(2, 2),
    }));
    // Rows of a revision the batch never headed: the batch is refused whole.
    let wrong = replica.delta(delta(2, vec![edits, rows(3, generation, 0, 2)]));
    assert!(
        matches!(wrong, Err(Problem::Resync { ref ids, .. }) if ids == &[PAGE]),
        "{wrong:?}"
    );
    let diff = replica.diff(PAGE).unwrap();
    assert_eq!(diff.rows.revision(), 1, "the edits weren't taken either");
    assert_eq!(diff.rows.len(), 4);
}

#[test]
fn edits_from_a_revision_not_held_drop_the_rows_and_the_window_watches_again() {
    let mut replica = offered(4);
    let generation = replica
        .watch_diff(PAGE, vec![Lines::new(0, 4)])
        .unwrap()
        .generation;
    replica
        .delta(delta(2, vec![rows(1, generation, 0, 4)]))
        .unwrap();
    let gap = Change::DiffEdits(Box::new(Edits {
        from: 2,
        edits: vec![Edit::Append(vec![(9, line(5))])],
        head: *head(3, 5),
    }));
    let applied = replica.delta(delta(3, vec![gap])).unwrap().unwrap();
    assert_eq!(applied.dropped, [PAGE]);
    assert_eq!(shown(&replica), [None, None, None, None, None]);
    let watch = replica.watch_diff(PAGE, vec![Lines::new(0, 5)]).unwrap();
    assert_eq!((watch.revision, watch.need), (3, vec![Lines::new(0, 5)]));
}

#[test]
fn colours_come_for_rows_held_at_the_revision_held() {
    let mut replica = offered(2);
    let generation = replica
        .watch_diff(PAGE, vec![Lines::new(0, 2)])
        .unwrap()
        .generation;
    let keyword = vec![Run {
        start: 0,
        end: 4,
        token: Token::Keyword,
    }];
    let colours = |revision: u64, row: u64| Change::DiffColours {
        id: PAGE,
        revision,
        rows: vec![(row, Vec::new(), keyword.clone())],
    };
    replica
        .delta(delta(
            2,
            vec![rows(1, generation, 0, 2), colours(1, 100), colours(7, 101)],
        ))
        .unwrap();
    let diff = replica.diff(PAGE).unwrap();
    assert_eq!(diff.colours(100).map(|c| &c.1), Some(&keyword));
    assert_eq!(diff.colours(101), None, "of another revision");
}

/// What's passed over changes no page, so nothing is drawn or measured again for it; a head
/// that only says something new of the hunks does.
#[test]
fn a_page_is_said_to_change_only_when_it_did() {
    let mut replica = offered(2);
    let generation = replica
        .watch_diff(PAGE, vec![Lines::new(0, 2)])
        .unwrap()
        .generation;
    let applied = replica
        .delta(delta(2, vec![rows(1, generation, 0, 2)]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.pages, [PAGE]);
    let colours = Change::DiffColours {
        id: PAGE,
        revision: 7,
        rows: vec![(100, Vec::new(), Vec::new())],
    };
    let same = Change::DiffHead(head(1, 2));
    let applied = replica
        .delta(delta(3, vec![colours, same]))
        .unwrap()
        .unwrap();
    assert!(applied.pages.is_empty(), "{:?}", applied.pages);
    let mut said = head(1, 2);
    said.of.title = "since a turn".into();
    let applied = replica
        .delta(delta(4, vec![Change::DiffHead(said)]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.pages, [PAGE]);
    assert!(applied.dropped.is_empty());
    assert_eq!(replica.diff(PAGE).unwrap().head.title, "since a turn");
}

/// Colours sent before the server heard that their row was scrolled away change nothing here,
/// and nor do those a row has already.
#[test]
fn colours_of_a_row_scrolled_away_change_nothing() {
    let mut replica = offered(6);
    let first = replica.watch_diff(PAGE, vec![Lines::new(0, 2)]).unwrap();
    replica
        .delta(delta(2, vec![rows(1, first.generation, 0, 2)]))
        .unwrap();
    let next = replica.watch_diff(PAGE, vec![Lines::new(4, 6)]).unwrap();
    replica
        .delta(delta(3, vec![rows(1, next.generation, 4, 6)]))
        .unwrap();
    assert!(shown(&replica)[0].is_none() && shown(&replica)[4].is_some());
    let colours = |row: u64| Change::DiffColours {
        id: PAGE,
        revision: 1,
        rows: vec![(
            row,
            Vec::new(),
            vec![Run {
                start: 0,
                end: 4,
                token: Token::Keyword,
            }],
        )],
    };
    let mut pages = |base, row| {
        let applied = replica.delta(delta(base, vec![colours(row)])).unwrap();
        applied.unwrap().pages
    };
    assert!(pages(4, 100).is_empty(), "of a row that went");
    assert_eq!(pages(5, 104), [PAGE]);
    assert!(pages(6, 104).is_empty(), "as they were");
}

#[test]
fn a_page_gone_or_left_out_of_a_whole_snapshot_is_let_go() {
    let mut replica = offered(2);
    replica.delta(delta(2, vec![Change::Gone(PAGE)])).unwrap();
    assert!(replica.diff(PAGE).is_none());
    let mut replica = offered(2);
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 9,
            objects: vec![Object::Shell(Box::default())],
            through: 0,
        })
        .unwrap();
    assert!(replica.diff(PAGE).is_none());
}

/// A snapshot restarts the page at its head, keeping the watch it answers: a fill from before
/// it, of an older revision, can't land after it.
#[test]
fn a_snapshot_restarts_the_page_and_an_older_fill_after_it_lands_nowhere() {
    let mut replica = offered(3);
    let first = replica
        .watch_diff(PAGE, vec![Lines::new(0, 3)])
        .unwrap()
        .generation;
    let newest = replica
        .watch_diff(PAGE, vec![Lines::new(0, 3)])
        .unwrap()
        .generation;
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 5,
            objects: vec![Object::Diff {
                head: head(2, 3),
                fills: vec![match rows(2, newest, 0, 1) {
                    Change::DiffRows(fill) => Fill { reset: 5, ..fill },
                    _ => unreachable!(),
                }],
            }],
            through: 0,
        })
        .unwrap();
    assert_eq!(shown(&replica), [Some("line 1".into()), None, None]);
    let late = replica.delta(delta(5, vec![rows(1, first, 0, 3)]));
    assert!(late.is_ok(), "{late:?}");
    assert_eq!(
        shown(&replica),
        [Some("line 1".into()), None, None],
        "nothing of revision 1"
    );
    assert_eq!(replica.diff(PAGE).unwrap().rows.generation(), newest);
}

/// A snapshot is a reset, whatever its pages are called (codex-review on #134's first slice,
/// 3): one that sends the page again under the same identity and revision starts it empty,
/// with none of the rows, the watch's ranges or the scroll's anchor from before, and a fill
/// made before it never lands on it, though every number it names is right.
#[test]
fn a_fill_from_before_a_snapshot_never_lands_though_the_page_is_named_the_same() {
    let mut replica = offered(3);
    let generation = replica
        .watch_diff(PAGE, vec![Lines::new(0, 3)])
        .unwrap()
        .generation;
    let before = rows(1, generation, 0, 3);
    replica.delta(delta(2, vec![before.clone()])).unwrap();
    replica.diff_mut(PAGE).unwrap().rows.anchor(102, 2);
    let mut fresh = Fill {
        id: PAGE,
        revision: 1,
        generation,
        reset: 5,
        first: 0,
        rows: vec![(500, line(77))],
    };
    let applied = replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 5,
            objects: vec![
                Object::Shell(Box::default()),
                Object::Diff {
                    head: head(1, 3),
                    fills: vec![fresh.clone()],
                },
            ],
            through: 0,
        })
        .unwrap();
    assert_eq!(applied.pages, [PAGE]);
    let now = [Some("line 77".into()), None, None];
    assert_eq!(shown(&replica), now);
    assert_eq!(replica.diff(PAGE).unwrap().rows.anchor_index(), None);
    replica.delta(delta(5, vec![before])).unwrap();
    assert_eq!(shown(&replica), now, "rows from before the snapshot");
    // One made after it, for the watch the server still answers, does.
    fresh.first = 1;
    fresh.rows = vec![(501, line(78))];
    replica
        .delta(delta(6, vec![Change::DiffRows(fresh)]))
        .unwrap();
    assert_eq!(shown(&replica)[1], Some("line 78".into()));
}

/// Rows inside a snapshot are taken only as that snapshot's (codex-review on 09adc8a0c, 15),
/// as rows in a batch are only after it: one naming an earlier reset lands nowhere, though it
/// comes last and every other number it names is right.
#[test]
fn a_snapshots_own_rows_are_taken_only_under_its_own_reset() {
    let mut replica = offered(3);
    let generation = replica
        .watch_diff(PAGE, vec![Lines::new(0, 3)])
        .unwrap()
        .generation;
    let fill = |reset: u64, n: usize| Fill {
        id: PAGE,
        revision: 1,
        generation,
        reset,
        first: 0,
        rows: vec![(500, line(n))],
    };
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 5,
            objects: vec![Object::Diff {
                head: head(1, 3),
                fills: vec![fill(5, 77), fill(1, 66)],
            }],
            through: 0,
        })
        .unwrap();
    assert_eq!(shown(&replica), [Some("line 77".into()), None, None]);
}
