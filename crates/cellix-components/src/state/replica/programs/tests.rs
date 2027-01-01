use cellix_wire::state::program::{Head, Line, Row, Span};
use cellix_wire::state::{
    Change, Delta, Lines, Mark, Object, ObjectId, ProgramTab, Shell, Snapshot, Start, VERSION,
};

use crate::state::replica::{Problem, Replica};

const PROGRAM: ObjectId = 9;

fn tab() -> ProgramTab {
    ProgramTab {
        id: PROGRAM,
        label: "zsh".into(),
        whole: "zsh".into(),
        serial: 1,
        name: "zsh".into(),
        agent: None,
        shell: true,
        task: false,
        browser: false,
        running: false,
        exited: false,
        context: None,
        mark: Some(Mark::Working),
        acp: false,
        helper: false,
        session: None,
        was: None,
    }
}

fn head(epoch: u32, base: u32, history: u32) -> Head {
    Head {
        columns: 20,
        rows: 3,
        epoch,
        base,
        history,
        ..Head::default()
    }
}

fn line(at: u32, text: &str) -> Line {
    Line {
        at,
        row: Row {
            spans: vec![Span {
                text: text.into(),
                ..Span::default()
            }],
        },
    }
}

fn text(replica: &Replica, at: u32) -> Option<String> {
    Some(replica.program(PROGRAM)?.line(at)?.text())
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

/// A program watched over lines 10..13, its screen, held after batch 1 with history line 8
/// besides.
fn holding() -> Replica {
    let mut replica = Replica::new(&Start {
        version: VERSION,
        epoch: 4,
        kinds: vec!["Shell".into(), "Program".into()],
        minor: 0,
    });
    let watch = replica.watch_program(PROGRAM, vec![Lines::new(10, 13)]);
    assert_eq!(watch.need, vec![Lines::new(10, 13)], "nothing held yet");
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![
                Object::Shell(Box::new(Shell {
                    revision: 1,
                    programs: vec![tab()],
                    ..Shell::default()
                })),
                Object::Program {
                    id: PROGRAM,
                    head: head(1, 10, 10),
                    generation: 1,
                    lines: vec![line(8, "old"), line(10, "a"), line(11, "b"), line(12, "c")],
                },
            ],
            through: 0,
        })
        .unwrap();
    replica
}

/// A program's lines are held by number: output that scrolls moves its head's base and the
/// lines held keep their numbers, while those neither watched nor on the screen go, as the
/// server stops comparing them; a watch asks only for lines not held; lines from an older
/// numbering go with it; and a line the head doesn't number is the server's mistake, asked
/// for again, with nothing of the batch applied.
#[test]
fn a_programs_lines_are_held_by_number_and_go_with_their_epoch() {
    let mut replica = holding();
    assert_eq!(text(&replica, 10).as_deref(), Some("a"));
    assert_eq!(replica.shell.programs[0].mark, Some(Mark::Working));

    // Two lines scroll into history: the head moves and two new lines come.
    let applied = (replica.delta(delta(
        1,
        vec![
            Change::Program {
                id: PROGRAM,
                head: head(1, 12, 12),
            },
            Change::Lines {
                id: PROGRAM,
                generation: 1,
                lines: vec![line(13, "d"), line(14, "e")],
            },
        ],
    )))
    .unwrap()
    .unwrap();
    assert_eq!(applied.programs, vec![PROGRAM]);
    let held: Vec<_> = (8..15).map(|at| text(&replica, at)).collect();
    assert_eq!(
        held,
        [
            None,
            None,
            Some("a"),
            Some("b"),
            Some("c"),
            Some("d"),
            Some("e")
        ]
        .map(|t| t.map(str::to_string))
        .to_vec(),
        "line 8 isn't kept or watched and goes as the screen moves on"
    );

    // Scrolled back, the window asks only for what it lacks.
    let watch = replica.watch_program(PROGRAM, vec![Lines::new(9, 15)]);
    assert_eq!(watch.need, vec![Lines::new(9, 10)]);
    assert!(replica.program(PROGRAM).unwrap().coming(9));

    // A line outside the numbering refuses the whole batch.
    let refused = replica.delta(delta(
        2,
        vec![
            Change::Lines {
                id: PROGRAM,
                generation: 2,
                lines: vec![line(9, "x")],
            },
            Change::Lines {
                id: PROGRAM,
                generation: 2,
                lines: vec![line(99, "x")],
            },
        ],
    ));
    assert!(
        matches!(refused, Err(Problem::Resync { ref ids, .. }) if ids == &[PROGRAM]),
        "{refused:?}"
    );
    assert_eq!(text(&replica, 9), None, "nothing of a refused batch");

    // A new epoch lets go of every line.
    replica
        .delta(delta(
            2,
            vec![Change::Program {
                id: PROGRAM,
                head: head(2, 0, 0),
            }],
        ))
        .unwrap();
    assert_eq!(replica.program(PROGRAM).unwrap().held(), 0);

    // Gone, it is let go of.
    replica
        .delta(delta(3, vec![Change::Gone(PROGRAM)]))
        .unwrap();
    assert!(replica.program(PROGRAM).is_none());
}
