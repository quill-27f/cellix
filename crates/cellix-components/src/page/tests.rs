use super::*;

/// A page's row: its text, enough to tell rows apart.
type Rows1 = Rows<&'static str>;

fn fill(
    revision: u64,
    generation: u32,
    first: u32,
    rows: &[(RowId, &'static str)],
) -> Fill<&'static str> {
    Fill {
        id: 40,
        revision,
        generation,
        reset: 0,
        first,
        rows: rows.to_vec(),
    }
}

fn texts(rows: &Rows1) -> Vec<Option<&'static str>> {
    (0..rows.len()).map(|i| rows.row(i).map(|r| r.1)).collect()
}

/// A page of `n` rows at revision 1, watched whole and filled.
fn filled(n: u32) -> Rows1 {
    const WORDS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut rows = Rows1::default();
    rows.head(1, n);
    // A little past its end, as a window's watch looks for rows added there.
    rows.watch(1, vec![Lines::new(0, n + 2)]);
    let all: Vec<_> = (0..n)
        .map(|i| (u64::from(i) + 1, WORDS[i as usize]))
        .collect();
    assert_eq!(rows.fill(fill(1, 1, 0, &all)), Ok(Took::Changed));
    rows
}

#[test]
fn a_late_fill_after_an_edit_fills_nothing_and_leaves_no_mixed_versions() {
    let mut rows = Rows1::default();
    rows.head(1, 3);
    assert_eq!(rows.watch(1, vec![Lines::new(0, 3)]), [Lines::new(0, 3)]);
    // A hunk kept between the watch and its answer: row 1 is another row at revision 2.
    let took = rows.edits(
        1,
        vec![Edit::Replace {
            at: 1,
            row: (9, "kept"),
        }],
        2,
        3,
    );
    assert_eq!(took, Ok(Took::Dropped), "what was asked at 1 won't come");
    // The answer at revision 1 comes after: it fills nothing.
    let late = fill(1, 1, 0, &[(1, "a"), (2, "b"), (3, "c")]);
    assert_eq!(rows.fill(late), Ok(Took::Passed));
    assert_eq!(texts(&rows), [None, Some("kept"), None]);
    // The window watches again and the holes fill at the new revision.
    assert_eq!(
        rows.watch(2, vec![Lines::new(0, 3)]),
        [Lines::new(0, 1), Lines::new(2, 3)]
    );
    assert_eq!(rows.fill(fill(2, 2, 0, &[(1, "a")])), Ok(Took::Changed));
    assert_eq!(rows.fill(fill(2, 2, 2, &[(3, "c")])), Ok(Took::Changed));
    assert_eq!(texts(&rows), [Some("a"), Some("kept"), Some("c")]);
    assert!(!rows.coming(0) && !rows.coming(2));
}

#[test]
fn rows_of_a_revision_not_yet_headed_or_past_the_end_or_unasked_are_refused() {
    let mut rows = Rows1::default();
    rows.head(1, 2);
    rows.watch(1, vec![Lines::new(0, 2)]);
    assert!(
        rows.fill(fill(2, 1, 0, &[(1, "a")])).is_err(),
        "newer revision"
    );
    assert!(
        rows.fill(fill(1, 1, 1, &[(2, "b"), (3, "c")])).is_err(),
        "past the end"
    );
    assert!(
        rows.fill(fill(1, 2, 0, &[(1, "a")])).is_err(),
        "a watch never sent"
    );
    assert_eq!(texts(&rows), [None, None], "nothing taken");
}

/// #111's rule, for pages: a window scrolling asks again before an answer comes, and the older
/// answer still fills where the newest watch looks.
#[test]
fn an_older_watchs_rows_are_kept_where_the_newest_still_looks() {
    let mut rows = Rows1::default();
    rows.head(1, 6);
    rows.watch(1, vec![Lines::new(0, 3)]);
    rows.watch(2, vec![Lines::new(2, 6)]);
    let older = fill(1, 1, 0, &[(1, "a"), (2, "b"), (3, "c")]);
    assert_eq!(rows.fill(older), Ok(Took::Changed));
    assert_eq!(texts(&rows), [None, None, Some("c"), None, None, None]);
    assert!(rows.coming(2), "still owed by the newest watch");
    let newer = fill(1, 2, 2, &[(3, "c"), (4, "d"), (5, "e"), (6, "f")]);
    assert_eq!(rows.fill(newer), Ok(Took::Changed));
    assert!(!rows.coming(2) && !rows.coming(5));
}

#[test]
fn edits_from_another_revision_are_a_gap_and_everything_held_goes() {
    let mut rows = filled(3);
    let took = rows.edits(4, vec![Edit::Truncate { rows: 1 }], 5, 1);
    assert_eq!(took, Ok(Took::Dropped));
    assert_eq!(rows.revision(), 5);
    assert_eq!(texts(&rows), [None]);
    assert_eq!(rows.watch(2, vec![Lines::new(0, 3)]), [Lines::new(0, 1)]);
}

#[test]
fn appends_truncates_and_invalidates_make_the_heads_count_or_nothing_changes() {
    let mut rows = filled(3);
    let wrong = rows.edits(1, vec![Edit::Append(vec![(7, "x")])], 2, 3);
    assert!(wrong.is_err());
    assert_eq!(rows.revision(), 1);
    assert_eq!(texts(&rows), [Some("a"), Some("b"), Some("c")], "untouched");
    let took = rows.edits(
        1,
        vec![
            Edit::Truncate { rows: 2 },
            Edit::Append(vec![(7, "x"), (8, "y")]),
        ],
        2,
        4,
    );
    assert_eq!(took, Ok(Took::Changed));
    assert_eq!(texts(&rows), [Some("a"), Some("b"), Some("x"), Some("y")]);
    let took = rows.edits(2, vec![Edit::Invalidate], 3, 6);
    assert_eq!(took, Ok(Took::Dropped));
    assert_eq!(texts(&rows), [None; 6], "the head's count, none of it held");
}

#[test]
fn scrolling_a_long_page_keeps_its_ranges_and_the_anchor_and_nothing_else() {
    let mut rows = filled(8);
    rows.anchor(2, 1);
    rows.watch(2, vec![Lines::new(5, 8)]);
    let held: Vec<u32> = rows.held().collect();
    assert_eq!(held, [1, 5, 6, 7], "the ranges, and the anchor's row");
    rows.anchor(7, 6);
    rows.watch(3, vec![Lines::new(0, 2)]);
    let held: Vec<u32> = rows.held().collect();
    assert_eq!(
        held,
        [1, 6],
        "row 0 went at the last watch, and isn't asked for here"
    );
}

#[test]
fn the_anchor_is_found_by_its_row_then_by_where_it_was() {
    let mut rows = filled(4);
    rows.anchor(3, 2);
    rows.edits(1, vec![Edit::Truncate { rows: 1 }], 2, 1)
        .unwrap();
    rows.edits(
        2,
        vec![Edit::Append(vec![(9, "new"), (3, "c"), (10, "z")])],
        3,
        4,
    )
    .unwrap();
    assert_eq!(rows.anchor_index(), Some(2), "found by its identity");
    rows.edits(3, vec![Edit::Invalidate], 4, 4).unwrap();
    assert_eq!(
        rows.anchor_index(),
        Some(2),
        "where it was, till it comes again"
    );
    rows.edits(4, vec![Edit::Truncate { rows: 1 }], 5, 1)
        .unwrap();
    assert_eq!(rows.anchor_index(), Some(0), "within the page");
}

/// Rows added at the end are held only where the newest watch looks (codex-review on #134's
/// first slice, 7): a diff that grows under a window that stays at its top doesn't come to be
/// held whole.
#[test]
fn rows_added_past_what_the_window_watches_are_not_kept() {
    let mut rows = Rows1::default();
    rows.head(1, 2);
    rows.watch(1, vec![Lines::new(0, 4)]);
    rows.fill(fill(1, 1, 0, &[(1, "a"), (2, "b")])).unwrap();
    for n in 0..50u32 {
        let id = u64::from(n);
        let added = vec![(100 + 2 * id, "x"), (101 + 2 * id, "y")];
        let revision = 1 + u64::from(n);
        (rows.edits(revision, vec![Edit::Append(added)], revision + 1, 4 + 2 * n)).unwrap();
    }
    assert_eq!(rows.len(), 102);
    assert_eq!(rows.held().collect::<Vec<_>>(), [0, 1, 2, 3]);
    // The rest is there to ask for.
    assert_eq!(
        rows.watch(2, vec![Lines::new(2, 8)]),
        [Lines::new(4, 8)],
        "holes, not rows lost"
    );
}

/// What a window asks for is always within what it watches, so it never waits on rows a
/// server passes over for being outside (`ReviewLink::watch`): whatever it holds, `need` and
/// the rows held are together all of the page the ranges cover, and nothing else is awaited.
#[test]
fn a_watch_never_needs_or_awaits_a_row_outside_its_ranges() {
    for held in 0..64u32 {
        let mut rows = Rows1::default();
        rows.head(1, 6);
        rows.watch(1, vec![Lines::new(0, 6)]);
        for at in (0..6).filter(|at| held & (1 << at) != 0) {
            rows.fill(fill(1, 1, at, &[(u64::from(at) + 1, "r")]))
                .unwrap();
        }
        for start in 0..8 {
            for end in start..9 {
                for more in [None, Some(Lines::new(4, 9))] {
                    let mut rows = rows.clone();
                    let ranges: Vec<Lines> =
                        [Lines::new(start, end)].into_iter().chain(more).collect();
                    let need = rows.watch(2, ranges.clone());
                    for at in 0..12 {
                        let looked = at < 6 && ranges.iter().any(|r| r.contains(at));
                        let asked = need.iter().any(|n| n.contains(at));
                        let owed = looked && rows.row(at).is_none();
                        assert_eq!(asked, owed, "row {at} of {ranges:?}, held {held:06b}");
                        assert!(!rows.coming(at) || owed, "awaits {at} of {ranges:?}");
                    }
                }
            }
        }
    }
}
