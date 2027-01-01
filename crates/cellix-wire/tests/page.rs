//! A diff page's messages on the wire (#134): they read back as written, a peer that doesn't
//! know them passes over them, and a watch that names no revision is written as 1.44 wrote it.

use cellix_wire::page::{Edit, Edits, Fill, Head};
use cellix_wire::review::{Basis, DiffHead, Hunk, HunkHead, Row, RowKind, Side};
use cellix_wire::state::{Change, Delta, Lines, Object, Run, Snapshot, Token, Watch};
use cellix_wire::{ClientMsg, ServerMsg};
use serde::{Deserialize, Serialize};

const PAGE: u64 = 40;

fn side(number: usize, text: &str) -> Side {
    Side {
        number,
        text: text.into(),
        changed: vec![(0, 3)],
        moved: false,
    }
}

fn head(revision: u64, rows: u32) -> Head<DiffHead> {
    Head {
        id: PAGE,
        revision,
        rows,
        of: DiffHead {
            files: None,
            around: None,
            said: None,
            asking: None,
            undo: None,
            carried: true,
            path: "src/lib.rs".into(),
            basis: Basis::Turn {
                commit: "abc123".into(),
                until: None,
            },
            title: String::new(),
            hunks: vec![HunkHead {
                hunk: Hunk {
                    old_start: 0,
                    old_len: 1,
                    new_start: 0,
                    new_len: 2,
                },
                label: "fn main()".into(),
                kept: true,
            }],
            new_lines: 2,
            drawn: 4,
        },
    }
}

fn rows() -> Vec<(u64, Row)> {
    vec![
        (1, Row::Header(0)),
        (
            2,
            Row::Line {
                left: Some(side(1, "old line")),
                right: Some(side(1, "new line")),
                kind: RowKind::Changed,
            },
        ),
        (
            3,
            Row::Line {
                left: None,
                right: Some(side(2, "added")),
                kind: RowKind::Added,
            },
        ),
    ]
}

fn round<T: Serialize + serde::de::DeserializeOwned>(msg: &T) -> T {
    cellix_wire::decode(&cellix_wire::encode(msg).unwrap()).unwrap()
}

#[test]
fn a_diff_pages_head_rows_edits_and_colours_read_back_as_written() {
    let fill = Fill {
        reset: 9,
        id: PAGE,
        revision: 2,
        generation: 3,
        first: 0,
        rows: rows(),
    };
    assert_eq!(fill.lines(), Lines::new(0, 3));
    let snapshot = ServerMsg::Snapshot(Snapshot {
        epoch: 1,
        seq: 1,
        objects: vec![Object::Diff {
            head: Box::new(head(2, 3)),
            fills: vec![fill.clone()],
        }],
        through: 0,
    });
    assert_eq!(round(&snapshot), snapshot);
    let delta = ServerMsg::Delta(Delta {
        epoch: 1,
        base: 1,
        seq: 2,
        through: 0,
        changes: vec![
            Change::DiffHead(Box::new(head(2, 3))),
            Change::DiffRows(fill),
            Change::DiffEdits(Box::new(Edits {
                from: 2,
                edits: vec![
                    Edit::Replace {
                        at: 2,
                        row: rows().pop().unwrap(),
                    },
                    Edit::Append(rows()),
                    Edit::Truncate { rows: 4 },
                    Edit::Invalidate,
                ],
                head: head(3, 4),
            })),
            Change::DiffColours {
                id: PAGE,
                revision: 3,
                rows: vec![(
                    2,
                    Vec::new(),
                    vec![Run {
                        start: 0,
                        end: 3,
                        token: Token::Keyword,
                    }],
                )],
            },
        ],
    });
    assert_eq!(round(&delta), delta);
    let watch = ClientMsg::Watch(Watch {
        id: PAGE,
        generation: 4,
        ranges: vec![Lines::new(0, 40)],
        need: vec![Lines::new(20, 40)],
        resolution: 0,
        revision: 3,
    });
    assert_eq!(round(&watch), watch);
}

/// `Change` as 1.44 has it, for the arms this test needs: a peer that doesn't know pages.
#[derive(Debug, Deserialize)]
enum Older {
    Gone(u64),
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

#[test]
fn a_peer_without_pages_reads_them_as_unknown_and_the_rest_of_the_batch_stands() {
    let changes = vec![
        Change::DiffRows(Fill {
            reset: 9,
            id: PAGE,
            revision: 1,
            generation: 1,
            first: 0,
            rows: rows(),
        }),
        Change::Gone(9),
    ];
    let older: Vec<Older> = cellix_wire::decode(&cellix_wire::encode(&changes).unwrap()).unwrap();
    let Older::Unknown(rmpv::Value::Map(unknown)) = &older[0] else {
        panic!("the page's rows read as unknown: {older:?}");
    };
    assert_eq!(unknown[0].0.as_str(), Some("DiffRows"));
    let Older::Gone(gone) = older[1] else {
        panic!("the change after it reads: {older:?}");
    };
    assert_eq!(gone, 9);
    // And an edit of a kind this side doesn't know reads as one, beside those it does.
    #[derive(Serialize)]
    enum NewerEdit {
        Move { from: u32, to: u32 },
        Truncate { rows: u32 },
    }
    let newer = vec![
        NewerEdit::Move { from: 1, to: 4 },
        NewerEdit::Truncate { rows: 2 },
    ];
    let edits: Vec<Edit<Row>> = cellix_wire::decode(&cellix_wire::encode(&newer).unwrap()).unwrap();
    assert!(matches!(edits[0], Edit::Unknown(_)), "{edits:?}");
    assert_eq!(edits[1], Edit::Truncate { rows: 2 });
}

/// A watch as 1.44 wrote it, without the revision a page's has.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Watch44 {
    id: u64,
    generation: u32,
    ranges: Vec<Lines>,
    need: Vec<Lines>,
    resolution: u16,
}

#[test]
fn a_watch_of_lines_is_written_as_1_44_wrote_it_and_read_both_ways() {
    let lines = Watch {
        id: 7,
        generation: 2,
        ranges: vec![Lines::new(0, 50)],
        need: vec![Lines::new(10, 50)],
        resolution: 0,
        revision: 0,
    };
    let old = Watch44 {
        id: 7,
        generation: 2,
        ranges: vec![Lines::new(0, 50)],
        need: vec![Lines::new(10, 50)],
        resolution: 0,
    };
    let bytes = cellix_wire::encode(&lines).unwrap();
    assert_eq!(bytes, cellix_wire::encode(&old).unwrap(), "the same bytes");
    assert_eq!(cellix_wire::decode::<Watch>(&bytes).unwrap(), lines);
    // One with a revision, read by a side that doesn't know it, passes over it.
    let page = Watch {
        revision: 5,
        ..lines
    };
    let read: Watch44 = cellix_wire::decode(&cellix_wire::encode(&page).unwrap()).unwrap();
    assert_eq!(read, old);
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
