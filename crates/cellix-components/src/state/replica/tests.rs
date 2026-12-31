use cellix_wire::state::{
    Change, Chunk, Delta, Head, Lines, Object, Shell, Snapshot, Start, Tab, VERSION,
};

use super::*;

const DOC: ObjectId = cellix_wire::state::FIRST_DOCUMENT;

fn start() -> Replica {
    Replica::new(&Start {
        version: VERSION,
        epoch: 4,
        kinds: vec!["Shell".into(), "Document".into()],
        minor: 0,
    })
}

fn head(text: &str, revision: u64) -> Head {
    Head {
        revision,
        lines: text.split('\n').count() as u32,
        bytes: text.len() as u64,
    }
}

/// A replica holding all of `text` as one document, at revision 1, after batch 1.
fn holding(text: &str) -> Replica {
    let mut replica = start();
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![
                Object::Shell(Box::new(Shell {
                    revision: 1,
                    tabs: vec![Tab {
                        id: DOC,
                        label: "a.txt".into(),
                        path: "a.txt".into(),
                        dirty: false,
                        ..Tab::default()
                    }],
                    active: Some(DOC),
                    ..Shell::default()
                })),
                Object::Document {
                    id: DOC,
                    head: head(text, 1),
                    generation: 1,
                    chunks: if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![Chunk {
                            first: 0,
                            start: 0,
                            text: text.into(),
                        }]
                    },
                },
            ],
            through: 0,
        })
        .unwrap();
    replica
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

/// A splice that leaves the document `lines` lines long.
fn splice(from: u64, at: u64, remove: u64, lines: u32, insert: &str) -> Change {
    Change::Splice {
        id: DOC,
        from,
        to: from + 1,
        at,
        remove,
        lines,
        insert: insert.into(),
        by: 0,
    }
}

fn lines(replica: &Replica) -> Vec<String> {
    let doc = replica.doc(DOC).unwrap();
    (0..doc.head.lines)
        .map(|n| doc.line(n).map_or("<missing>".into(), str::to_string))
        .collect()
}

/// Rebuilds the whole text of a document the replica holds all of.
fn whole(replica: &Replica) -> String {
    lines(replica).join("\n")
}

#[test]
fn a_snapshot_gives_each_line_and_where_it_starts() {
    let replica = holding("one\ntwo 世界\nthree\n");
    assert_eq!(lines(&replica), ["one", "two 世界", "three", ""]);
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.line_start(1), Some(4));
    assert_eq!(doc.line_start(3), Some(doc.head.bytes));
    assert_eq!(doc.byte_at(1, 5), Some(4 + "two 世".len() as u64));
    assert_eq!(doc.position_of(4 + "two 世".len() as u64), Some((1, 5)));
    assert_eq!(doc.position_of(doc.head.bytes), Some((3, 0)));
    assert!(doc.missing(Lines::new(0, 100)).is_empty());
}

#[test]
fn splices_change_the_text_as_the_server_did() {
    let mut text = String::from("alpha\nbeta\ngamma\n");
    let mut replica = holding(&text);
    let edits: Vec<(u64, u64, &str)> = vec![
        (0, 0, "x"),
        (6, 0, "\n"),
        (3, 5, ""),
        // "xalbeta\ngamma\n" by now: its "mma\n".
        (10, 4, "ma\nomega"),
        (0, 0, "日本\n"),
    ];
    let mut revision = 1;
    for (n, (at, remove, insert)) in edits.into_iter().enumerate() {
        text.replace_range(at as usize..(at + remove) as usize, insert);
        let lines = text.split('\n').count() as u32;
        replica
            .delta(delta(
                n as u64 + 1,
                vec![splice(revision, at, remove, lines, insert)],
            ))
            .unwrap();
        revision += 1;
        assert_eq!(whole(&replica), text, "after edit {n}");
        assert_eq!(replica.doc(DOC).unwrap().head, head(&text, revision));
    }
}

#[test]
fn a_splice_outside_what_is_held_moves_the_chunks_after_it() {
    let mut replica = start();
    let text = "l0\nl1\nl2\nl3\nl4\n";
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![Object::Document {
                id: DOC,
                head: head(text, 1),
                generation: 1,
                chunks: vec![Chunk {
                    first: 3,
                    start: 9,
                    text: "l3\nl4\n".into(),
                }],
            }],
            through: 0,
        })
        .unwrap();
    // Two lines added at the top, which isn't held.
    replica
        .delta(delta(1, vec![splice(1, 0, 0, 8, "n0\nn1\n")]))
        .unwrap();
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.line(5), Some("l3"));
    assert_eq!(doc.line_start(5), Some(15));
    assert_eq!(doc.missing(Lines::new(0, 8)), [Lines::new(0, 5)]);
    // A line joined across the held chunk's start: it can't be known, so it's let go.
    let applied = replica
        .delta(delta(2, vec![splice(2, 14, 1, 7, "")]))
        .unwrap()
        .unwrap();
    assert_eq!(applied.dropped, [DOC]);
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.line(4), None);
    assert_eq!(doc.head.lines, 7);
}

#[test]
fn a_batch_that_does_not_fit_changes_nothing() {
    let mut replica = holding("one\ntwo\n");
    let before = whole(&replica);
    // The first change is fine, the second names a revision the document isn't at: neither
    // is applied.
    let problem = replica
        .delta(delta(
            1,
            vec![splice(1, 0, 0, 3, "x"), splice(5, 0, 0, 3, "y")],
        ))
        .unwrap_err();
    assert!(matches!(problem, Problem::Resync { ref ids, .. } if ids == &[DOC]));
    assert_eq!(whole(&replica), before);
    assert_eq!(replica.seq, 1);
    // Inside a character.
    let mut replica = holding("世界\n");
    let problem = replica
        .delta(delta(1, vec![splice(1, 1, 1, 2, "")]))
        .unwrap_err();
    assert!(matches!(problem, Problem::Resync { .. }));
    // Past the end.
    let problem = replica
        .delta(delta(1, vec![splice(1, 3, 99, 2, "")]))
        .unwrap_err();
    assert!(matches!(problem, Problem::Resync { .. }));
    // A line count that doesn't fit what is held.
    let problem = replica
        .delta(delta(1, vec![splice(1, 0, 3, 5, "")]))
        .unwrap_err();
    assert!(matches!(problem, Problem::Resync { .. }));
    assert_eq!(lines(&replica), ["世界", ""]);
}

#[test]
fn a_gap_a_repeat_and_another_epoch_are_told_apart() {
    let mut replica = holding("a\n");
    let mut skipped = delta(2, vec![splice(1, 0, 0, 2, "x")]);
    skipped.seq = 3;
    assert_eq!(
        replica.delta(skipped).unwrap_err(),
        Problem::Gap { last_good: 1 }
    );
    replica
        .delta(delta(1, vec![splice(1, 0, 0, 2, "x")]))
        .unwrap();
    // The same batch again is passed over.
    assert_eq!(
        replica.delta(delta(1, vec![splice(1, 0, 0, 2, "x")])),
        Ok(None)
    );
    assert_eq!(whole(&replica), "xa\n");
    let mut other = delta(2, Vec::new());
    other.epoch = 5;
    assert_eq!(replica.delta(other).unwrap_err(), Problem::Epoch);
}

#[test]
fn something_unreadable_asks_for_a_snapshot_then_gives_up() {
    let mut replica = holding("a\n");
    let unknown = Change::Unknown(cellix_wire::rmpv::Value::from("Fold"));
    let problem = replica
        .delta(delta(1, vec![splice(1, 0, 0, 2, "x"), unknown]))
        .unwrap_err();
    assert!(matches!(problem, Problem::Resync { ref ids, .. } if ids.is_empty()));
    assert_eq!(whole(&replica), "a\n");
    let snapshot = |seq| Snapshot {
        epoch: 4,
        seq,
        objects: vec![Object::Unknown(cellix_wire::rmpv::Value::from("Fold"))],
        through: 0,
    };
    assert!(replica.snapshot(snapshot(2)).is_err());
    assert!(replica.unreadable());
    assert!(replica.snapshot(snapshot(3)).is_err());
    assert!(replica.unreadable(), "still unreadable: back to frames");
}

#[test]
fn an_answer_to_an_older_watch_is_passed_over() {
    let mut replica = start();
    let text = "a\nb\nc\nd\n";
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![Object::Document {
                id: DOC,
                head: head(text, 1),
                generation: 0,
                chunks: Vec::new(),
            }],
            through: 0,
        })
        .unwrap();
    let first = replica.watch(DOC, vec![Lines::new(0, 2)]);
    let second = replica.watch(DOC, vec![Lines::new(2, 4)]);
    assert_eq!((first.generation, second.generation), (1, 2));
    let chunk = |generation, first, start, text: &str| Change::Chunk {
        id: DOC,
        generation,
        revision: 1,
        chunk: Chunk {
            first,
            start,
            text: text.into(),
        },
    };
    replica
        .delta(delta(
            1,
            vec![chunk(1, 0, 0, "a\nb\n"), chunk(2, 2, 4, "c\nd\n")],
        ))
        .unwrap();
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.line(0), None, "the late answer isn't taken");
    assert_eq!(doc.line(2), Some("c"));
    assert_eq!(doc.line(4), Some(""));
}

#[test]
fn eviction_keeps_whole_lines_and_what_is_let_go_is_missing() {
    let text: String = (0..100).map(|n| format!("line {n}\n")).collect();
    let mut replica = holding(&text);
    let doc = replica.doc_mut(DOC).unwrap();
    doc.evict(&[Lines::new(40, 60)]);
    assert_eq!(doc.held(), [Lines::new(40, 60)]);
    assert_eq!(doc.line(40), Some("line 40"));
    assert_eq!(
        doc.line_start(40),
        Some(text.find("line 40").unwrap() as u64)
    );
    assert_eq!(doc.line(39), None);
    assert_eq!(
        doc.missing(Lines::new(30, 70)),
        [Lines::new(30, 40), Lines::new(60, 70)]
    );
    assert!(doc.held_bytes() < text.len() / 4);
}

#[test]
fn a_closed_document_goes_with_the_tab() {
    let mut replica = holding("a\n");
    replica
        .delta(delta(
            1,
            vec![Change::Shell(Shell::default()), Change::Gone(DOC)],
        ))
        .unwrap();
    assert!(replica.doc(DOC).is_none());
    assert!(replica.shell.tabs.is_empty());
}

/// A lone CR, CR LF and a line separator break lines as the server's text counts them.
#[test]
fn every_line_break_the_server_counts_breaks_a_line_here() {
    let text = "a\rb\r\nc\u{2028}d\ne";
    let mut replica = start();
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![Object::Document {
                id: DOC,
                head: Head {
                    revision: 1,
                    lines: 5,
                    bytes: text.len() as u64,
                },
                generation: 0,
                chunks: vec![Chunk {
                    first: 0,
                    start: 0,
                    text: text.into(),
                }],
            }],
            through: 0,
        })
        .unwrap();
    assert_eq!(lines(&replica), ["a", "b", "c", "d", "e"]);
    // A line feed after the lone CR makes one break of the two lines' end.
    replica
        .delta(delta(1, vec![splice(1, 2, 0, 5, "\n")]))
        .unwrap();
    assert_eq!(lines(&replica), ["a", "b", "c", "d", "e"]);
    assert_eq!(replica.doc(DOC).unwrap().line_start(1), Some(3));
}

#[test]
fn an_empty_document_has_one_empty_line() {
    let mut replica = holding("");
    assert_eq!(lines(&replica), [""]);
    replica
        .delta(delta(1, vec![splice(1, 0, 0, 1, "hi")]))
        .unwrap();
    // It replaced the whole of the document, so all of it is known: what was put in.
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.head, head("hi", 2));
    assert_eq!(doc.missing(Lines::new(0, 1)), []);
    assert_eq!(lines(&replica), ["hi"]);
}

fn entry(name: &str, dir: bool, id: ObjectId) -> cellix_wire::state::Entry {
    cellix_wire::state::Entry {
        name: name.into(),
        dir,
        ignored: false,
        status: None,
        id,
    }
}

fn names(replica: &Replica, id: ObjectId) -> Vec<String> {
    (replica.folder(id).unwrap().entries.iter())
        .map(|e| e.name.clone())
        .collect()
}

/// The tree's folder after the window opened it and was sent it, after batch 2.
fn with_tree() -> Replica {
    use cellix_wire::state::{Folder, TREE};
    let mut replica = holding("a\n");
    replica.watch_folder(TREE);
    replica
        .delta(delta(
            1,
            vec![Change::Folder(Folder {
                id: TREE,
                path: String::new(),
                revision: 1,
                entries: vec![entry("src", true, 30), entry("a.txt", false, 0)],
            })],
        ))
        .unwrap()
        .unwrap();
    replica
}

/// A folder's names change in order and keep the tree's order: one that came takes its
/// place, one that changed is replaced, one that went goes.
#[test]
fn a_folder_s_names_change_in_the_tree_s_order() {
    use cellix_wire::state::TREE;
    let mut replica = with_tree();
    assert_eq!(names(&replica, TREE), ["src", "a.txt"]);
    let mut changed = entry("a.txt", false, 0);
    changed.status = Some('M');
    let applied = replica
        .delta(delta(
            2,
            vec![Change::Entries {
                id: TREE,
                from: 1,
                to: 2,
                set: vec![entry("b.txt", false, 0), entry("docs", true, 31), changed],
                removed: Vec::new(),
            }],
        ))
        .unwrap()
        .unwrap();
    assert_eq!(applied.folders, [TREE]);
    assert_eq!(names(&replica, TREE), ["docs", "src", "a.txt", "b.txt"]);
    assert_eq!(replica.folder(TREE).unwrap().entries[2].status, Some('M'));
    replica
        .delta(delta(
            3,
            vec![Change::Entries {
                id: TREE,
                from: 2,
                to: 3,
                set: Vec::new(),
                removed: vec!["src".into()],
            }],
        ))
        .unwrap();
    assert_eq!(names(&replica, TREE), ["docs", "a.txt", "b.txt"]);
}

/// A batch whose folder change doesn't fit what is held changes nothing, the documents in
/// it included: names from another revision, a name going that isn't held, a folder out of
/// order or with a name twice, and a file with a folder's identity.
#[test]
fn a_folder_change_that_does_not_fit_changes_nothing() {
    use cellix_wire::state::{Folder, TREE};
    let base = with_tree();
    let entries = |from, set, removed: Vec<&str>| Change::Entries {
        id: TREE,
        from,
        to: from + 1,
        set,
        removed: removed.into_iter().map(String::from).collect(),
    };
    let whole_folder = |entries| {
        Change::Folder(Folder {
            id: TREE,
            path: String::new(),
            revision: 9,
            entries,
        })
    };
    let bad = [
        entries(5, vec![entry("c.txt", false, 0)], Vec::new()),
        entries(1, Vec::new(), vec!["nothing.txt"]),
        entries(1, vec![entry("x", false, 44)], Vec::new()),
        whole_folder(vec![entry("b", false, 0), entry("a", false, 0)]),
        whole_folder(vec![entry("a", false, 0), entry("a", false, 0)]),
        whole_folder(vec![entry("../up", false, 0)]),
    ];
    for change in bad {
        let mut replica = base.clone();
        let problem = replica
            .delta(delta(2, vec![splice(1, 0, 0, 2, "x"), change.clone()]))
            .unwrap_err();
        assert!(
            matches!(problem, Problem::Resync { ref ids, .. } if ids == &[TREE]),
            "{change:?}: {problem:?}"
        );
        assert_eq!(names(&replica, TREE), ["src", "a.txt"], "{change:?}");
        assert_eq!(whole(&replica), "a\n", "the splice beside it stays out");
        assert_eq!(replica.seq, 2);
    }
}

/// A folder let go of is held no more, and one sent after that is passed over.
#[test]
fn a_folder_let_go_of_is_not_taken_again() {
    use cellix_wire::state::{Folder, TREE};
    let mut replica = with_tree();
    let watch = replica.unwatch_folder(TREE);
    assert!(watch.ranges.is_empty());
    assert!(replica.folder(TREE).is_none());
    replica
        .delta(delta(
            2,
            vec![Change::Folder(Folder {
                id: TREE,
                path: String::new(),
                revision: 2,
                entries: Vec::new(),
            })],
        ))
        .unwrap();
    assert!(replica.folder(TREE).is_none() && !replica.folder_open(TREE));
}

/// A question comes, is asked again in other words in its place, and goes when answered;
/// a whole snapshot holds exactly the questions it carries.
#[test]
fn a_question_comes_changes_and_goes() {
    use cellix_wire::state::{Button, Question};
    let ask = |id, title: &str| Question {
        id,
        title: title.into(),
        detail: String::new(),
        buttons: vec![Button {
            label: "OK".into(),
            destructive: false,
            waits: false,
        }],
        default: None,
        cancel: None,
    };
    let mut replica = holding("a\n");
    let applied = replica
        .delta(delta(1, vec![Change::Question(ask(40, "First?"))]))
        .unwrap()
        .unwrap();
    assert!(applied.questions);
    replica
        .delta(delta(
            2,
            vec![
                Change::Question(ask(41, "Second?")),
                Change::Question(ask(40, "First, again?")),
            ],
        ))
        .unwrap();
    let titles = |r: &Replica| {
        r.questions
            .iter()
            .map(|q| q.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&replica), ["First, again?", "Second?"]);
    replica.delta(delta(3, vec![Change::Gone(40)])).unwrap();
    assert_eq!(titles(&replica), ["Second?"]);
    // A snapshot of everything holds what it carries, and no more.
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 9,
            objects: vec![
                Object::Shell(Box::new(replica.shell.clone())),
                Object::Question(ask(42, "Third?")),
            ],
            through: 0,
        })
        .unwrap();
    assert_eq!(titles(&replica), ["Third?"]);
}

/// A folder closed and opened again takes its whole listing first: changes still on their
/// way from the watch before are passed over, not taken as a broken batch.
#[test]
fn a_folder_opened_again_takes_its_whole_listing_first() {
    use cellix_wire::state::{Folder, TREE};
    let mut replica = with_tree();
    replica.unwatch_folder(TREE);
    replica.watch_folder(TREE);
    let late = Change::Entries {
        id: TREE,
        from: 1,
        to: 2,
        set: vec![entry("b.txt", false, 0)],
        removed: Vec::new(),
    };
    replica.delta(delta(2, vec![late])).unwrap();
    assert!(
        replica.folder(TREE).is_none(),
        "nothing taken before the whole listing"
    );
    assert!(replica.folder_open(TREE));
    let whole = Folder {
        id: TREE,
        path: String::new(),
        revision: 2,
        entries: vec![entry("src", true, 30), entry("a.txt", false, 0)],
    };
    replica
        .delta(delta(3, vec![Change::Folder(whole)]))
        .unwrap();
    assert_eq!(names(&replica, TREE), ["src", "a.txt"]);
}

/// A folder gone before its first listing came isn't left open and empty.
#[test]
fn a_folder_gone_before_its_listing_is_closed() {
    let mut replica = holding("a\n");
    replica.watch_folder(30);
    replica.delta(delta(1, vec![Change::Gone(30)])).unwrap();
    assert!(!replica.folder_open(30));
}

/// A chunk that overlaps part of what's held replaces only the lines it holds: those before
/// and after it are kept. The whole held chunk went, and with it lines in view that the window
/// had asked for and wouldn't ask for again (the restart PTY test, typing after a resize).
#[test]
fn a_chunk_over_part_of_what_is_held_keeps_the_rest() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let mut replica = holding(&text);
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let id = DOC;
    let watch = replica.watch(id, vec![Lines::new(2, 46)]);
    assert_eq!(replica.doc(id).unwrap().held(), [Lines::new(2, 46)]);
    let chunk = |first: usize, end: usize| Change::Chunk {
        id,
        generation: watch.generation,
        revision: 1,
        chunk: Chunk {
            first: first as u32,
            start: starts[first] as u64,
            text: text[starts[first]..starts[end]].into(),
        },
    };
    replica.delta(delta(1, vec![chunk(36, 56)])).unwrap();
    assert_eq!(replica.doc(id).unwrap().held(), [Lines::new(2, 56)]);
    // One inside what's held changes nothing; one over its start keeps its end.
    replica.delta(delta(2, vec![chunk(10, 20)])).unwrap();
    assert_eq!(replica.doc(id).unwrap().held(), [Lines::new(2, 56)]);
    replica.delta(delta(3, vec![chunk(0, 5)])).unwrap();
    assert_eq!(replica.doc(id).unwrap().held(), [Lines::new(0, 56)]);
    let doc = replica.doc(id).unwrap();
    for n in 0..56 {
        assert_eq!(doc.line(n), Some(format!("line {n}").as_str()));
    }
}

/// An edit within a line keeps the line's colours on its words until the server's come, by bytes
/// and not by letters: the line went plain at each key and coloured again a moment later.
#[test]
fn a_lines_colours_move_with_its_words_as_it_is_typed_in() {
    use cellix_wire::state::{Run, Token};
    let mut replica = holding("é let ab = \"x\"; // no\n");
    let run = |start, end, token| Run { start, end, token };
    let first = vec![
        run(3, 6, Token::Keyword),
        run(7, 9, Token::Function),
        run(12, 15, Token::String),
        run(17, 22, Token::Comment),
    ];
    let lines = vec![(0, first)];
    let colours = Change::Colours {
        id: DOC,
        revision: 1,
        lines,
    };
    replica.delta(delta(1, vec![colours])).unwrap();
    let now = |replica: &Replica| {
        let doc = replica.doc(DOC).unwrap();
        let text = doc.line(0).unwrap().to_string();
        let runs = doc.colours(0).iter();
        runs.map(|r| text[r.start as usize..r.end as usize].to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(now(&replica), ["let", "ab", "\"x\"", "// no"]);
    let mut seq = 1;
    let mut edit = |replica: &mut Replica, at, remove, insert: &str| {
        seq += 1;
        let change = splice(seq - 1, at, remove, 2, insert);
        replica.delta(delta(seq, vec![change])).unwrap();
    };
    // On to a name, inside a string, before a keyword and on to it, and on to a comment.
    edit(&mut replica, 9, 0, "c");
    assert_eq!(now(&replica), ["let", "abc", "\"x\"", "// no"]);
    edit(&mut replica, 14, 0, "é");
    assert_eq!(now(&replica), ["let", "abc", "\"éx\"", "// no"]);
    edit(&mut replica, 3, 0, " ");
    assert_eq!(now(&replica), ["let", "abc", "\"éx\"", "// no"]);
    edit(&mut replica, 7, 0, "s");
    assert_eq!(now(&replica), ["let", "abc", "\"éx\"", "// no"]);
    let end = replica.doc(DOC).unwrap().head.bytes - 1;
    edit(&mut replica, end, 0, "w");
    assert_eq!(now(&replica), ["let", "abc", "\"éx\"", "// now"]);
    // The name taken away whole takes its colour with it.
    edit(&mut replica, 9, 3, "");
    assert_eq!(now(&replica), ["let", "\"éx\"", "// now"]);
}

/// A document's colours come by line at a revision, and stay with their lines across an
/// edit: the lines a new line's end touched lose theirs until new ones come, those after it move with it,
/// and colours of a revision the document has moved past aren't taken.
#[test]
fn colours_stay_with_their_lines_across_an_edit() {
    use cellix_wire::state::{Run, Token};
    let mut replica = holding("fn a\nfn b\nfn c\nfn d\n");
    let run = |token| {
        vec![Run {
            start: 0,
            end: 2,
            token,
        }]
    };
    let colours = |revision, lines: &[u32]| Change::Colours {
        id: DOC,
        revision,
        lines: lines.iter().map(|l| (*l, run(Token::Keyword))).collect(),
    };
    replica
        .delta(delta(1, vec![colours(1, &[0, 1, 2, 3])]))
        .unwrap();
    let coloured = |replica: &Replica| -> Vec<u32> {
        let doc = replica.doc(DOC).unwrap();
        (0..doc.head.lines)
            .filter(|l| !doc.colours(*l).is_empty())
            .collect()
    };
    assert_eq!(coloured(&replica), [0, 1, 2, 3]);
    // A new line typed inside line 1: line 1 and the new line 2 wait for theirs, and lines 2
    // and 3 move down to 3 and 4.
    replica
        .delta(delta(2, vec![splice(1, 7, 0, 6, "x\ny")]))
        .unwrap();
    assert_eq!(coloured(&replica), [0, 3, 4]);
    // Colours read at the revision before the edit are of lines that have moved.
    replica.delta(delta(3, vec![colours(1, &[1, 2])])).unwrap();
    assert_eq!(coloured(&replica), [0, 3, 4]);
    replica.delta(delta(4, vec![colours(2, &[1, 2])])).unwrap();
    assert_eq!(coloured(&replica), [0, 1, 2, 3, 4]);
    // Two lines joined into one: the joined line waits, the rest move up.
    replica
        .delta(delta(5, vec![splice(2, 4, 1, 5, "")]))
        .unwrap();
    assert_eq!(coloured(&replica), [1, 2, 3]);
}

/// A window keeps colours only of the lines it holds, so the server, which knows what it
/// sent, knows what it keeps: they go with the text let go, colours of a line not held are
/// passed over, and an edit where nothing is held moves those after it by their bytes rather
/// than losing them all.
#[test]
fn colours_are_kept_only_with_held_lines_and_move_past_an_edit_not_held() {
    use cellix_wire::state::{Run, Token};
    let text: String = (0..100).map(|n| format!("fn f{n}\n")).collect();
    let mut replica = holding(&text);
    let runs = vec![Run {
        start: 0,
        end: 2,
        token: Token::Keyword,
    }];
    let colours = |revision, lines: Vec<u32>| Change::Colours {
        id: DOC,
        revision,
        lines: lines.into_iter().map(|l| (l, runs.clone())).collect(),
    };
    replica
        .delta(delta(1, vec![colours(1, (0..100).collect())]))
        .unwrap();
    let coloured = |replica: &Replica| -> Vec<u32> {
        let doc = replica.doc(DOC).unwrap();
        (0..doc.head.lines)
            .filter(|l| !doc.colours(*l).is_empty())
            .collect()
    };
    replica.doc_mut(DOC).unwrap().evict(&[Lines::new(40, 60)]);
    assert_eq!(coloured(&replica), (40..60).collect::<Vec<_>>());
    replica.delta(delta(2, vec![colours(1, vec![10])])).unwrap();
    assert_eq!(
        coloured(&replica),
        (40..60).collect::<Vec<_>>(),
        "line 10 isn't held"
    );
    // Two lines put at the top, which isn't held: the held lines and their colours move.
    replica
        .delta(delta(3, vec![splice(1, 0, 0, 103, "a\nb\n")]))
        .unwrap();
    assert_eq!(replica.doc(DOC).unwrap().line(42), Some("fn f40"));
    assert_eq!(coloured(&replica), (42..62).collect::<Vec<_>>());
}

/// A replica told of `text` at revision 1, holding none of it yet.
fn told(text: &str) -> Replica {
    let mut replica = start();
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![Object::Document {
                id: DOC,
                head: head(text, 1),
                generation: 0,
                chunks: Vec::new(),
            }],
            through: 0,
        })
        .unwrap();
    replica
}

/// Lines `from..to` of `text` as a chunk, in an answer to watch `generation` at `revision`.
fn answer(text: &str, generation: u32, revision: u64, from: u32, to: u32) -> Change {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    Change::Chunk {
        id: DOC,
        generation,
        revision,
        chunk: Chunk {
            first: from,
            start: starts[from as usize] as u64,
            text: text[starts[from as usize]..starts[to as usize]].into(),
        },
    }
}

/// A window scrolling asks again sooner than an answer comes back over a slow link (#111):
/// when the older watch's answer comes, after the newer watch, it's kept where the newer one
/// still looks. It was passed over, and every answer was an older watch's until the wheel
/// stopped.
#[test]
fn an_older_watchs_answer_is_kept_where_the_newest_still_looks() {
    let text: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut replica = told(&text);
    replica.watch(DOC, vec![Lines::new(0, 4)]);
    replica.watch(DOC, vec![Lines::new(1, 6)]);
    replica
        .delta(delta(
            1,
            vec![answer(&text, 1, 1, 0, 4), answer(&text, 2, 1, 4, 6)],
        ))
        .unwrap();
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.line(0), None, "outside the newest watch");
    assert_eq!(
        doc.line(1),
        Some("line 1"),
        "the older answer, where it still looks"
    );
    assert_eq!(doc.line(5), Some("line 5"));
    assert_eq!(doc.held(), [Lines::new(1, 6)]);
    assert!(!doc.coming(2) && !doc.coming(5), "nothing left on its way");
    // The newer watch's own answer to the same lines, after it, changes nothing.
    replica
        .delta(delta(2, vec![answer(&text, 2, 1, 1, 4)]))
        .unwrap();
    assert_eq!(
        lines(&replica)[1..6],
        ["line 1", "line 2", "line 3", "line 4", "line 5"]
    );
}

/// An edit the server made after its older answer can't be under it: an answer of an older
/// revision is dropped, never put over the newer text, and one to the newest watch of another
/// revision is a problem, as it was.
#[test]
fn an_older_answer_of_an_older_revision_is_dropped_not_taken_over_an_edit() {
    let text: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut replica = told(&text);
    replica.watch(DOC, vec![Lines::new(0, 4)]);
    replica.watch(DOC, vec![Lines::new(0, 6)]);
    let edited = format!("X{text}");
    replica
        .delta(delta(
            1,
            vec![
                splice(1, 0, 0, 11, "X"),
                answer(&text, 1, 1, 0, 4),
                answer(&edited, 2, 2, 0, 6),
            ],
        ))
        .unwrap();
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.line(0), Some("Xline 0"), "the newer text");
    assert_eq!(doc.line(3), Some("line 3"));
    let wrong = replica.delta(delta(2, vec![answer(&text, 2, 1, 6, 8)]));
    assert!(
        wrong.is_err(),
        "the newest watch's answer of another revision"
    );
}

/// After a snapshot, which the replica takes as asked for again, nothing of a watch before it
/// is taken: the window watches again first.
#[test]
fn after_a_snapshot_no_older_watchs_answer_is_taken() {
    let text: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut replica = told(&text);
    replica.watch(DOC, vec![Lines::new(0, 4)]);
    replica.watch(DOC, vec![Lines::new(0, 6)]);
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 2,
            objects: vec![Object::Document {
                id: DOC,
                head: head(&text, 1),
                generation: 1,
                chunks: Vec::new(),
            }],
            through: 0,
        })
        .unwrap();
    replica
        .delta(delta(2, vec![answer(&text, 1, 1, 0, 4)]))
        .unwrap();
    let doc = replica.doc(DOC).unwrap();
    assert_eq!(doc.generation, 2);
    assert_eq!(doc.line(0), None);
    assert!(doc.held().is_empty());
}

/// A line asked for that never comes (refused, or let go by the server) doesn't wait for good:
/// the next watch asks for every line it looks at that isn't held, on its way or not, and the
/// answer that comes twice is taken twice, the same.
#[test]
fn a_line_that_never_comes_is_asked_for_again_by_the_next_watch() {
    let text: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut replica = told(&text);
    replica.watch(DOC, vec![Lines::new(0, 4)]);
    let second = replica.watch(DOC, vec![Lines::new(0, 6)]);
    assert_eq!(second.need, [Lines::new(0, 6)]);
    replica
        .delta(delta(
            1,
            vec![answer(&text, 1, 1, 0, 4), answer(&text, 2, 1, 0, 6)],
        ))
        .unwrap();
    assert_eq!(replica.doc(DOC).unwrap().held(), [Lines::new(0, 6)]);
}
