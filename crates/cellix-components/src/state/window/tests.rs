//! The window against a replica fed by hand, standing for the server.

use cellix_wire::state::{
    Change, Chunk, Delta, Head, Object, Shell, Snapshot, Start, Tab, VERSION, Watch,
};

use super::*;
use cellix_render::{RegionKind, region};

const A: ObjectId = 7;
const B: ObjectId = 8;

struct Fixture {
    replica: Replica,
    window: Window,
    grid: Grid,
    seq: u64,
    revision: u64,
    sent: Vec<ClientMsg>,
    copied: Vec<String>,
}

fn head(text: &str, revision: u64) -> Head {
    Head {
        revision,
        lines: text.split('\n').count() as u32,
        bytes: text.len() as u64,
    }
}

fn tab(id: ObjectId, label: &str, dirty: bool) -> Tab {
    Tab {
        id,
        label: label.into(),
        path: label.into(),
        dirty,
        ..Tab::default()
    }
}

/// A window of 40 × 8 cells holding all of `text` as document A, beside an unwatched B.
fn fixture(text: &str) -> Fixture {
    let mut replica = Replica::new(&Start {
        version: VERSION,
        epoch: 2,
        kinds: Vec::new(),
    });
    let applied = replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 1,
            objects: vec![
                Object::Shell(Shell {
                    revision: 1,
                    tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
                    active: Some(A),
                    ..Shell::default()
                }),
                Object::Document {
                    id: A,
                    head: head(text, 1),
                    generation: 0,
                    chunks: vec![Chunk {
                        first: 0,
                        start: 0,
                        text: text.into(),
                    }],
                },
            ],
            through: 0,
        })
        .unwrap();
    let mut window = Window::new((40, 8), 2);
    let mut f = Fixture {
        replica,
        window: Window::default(),
        grid: Grid::new(1, 1, TEXT),
        seq: 1,
        revision: 1,
        sent: Vec::new(),
        copied: Vec::new(),
    };
    let out = window.applied(&mut f.replica, &applied);
    f.window = window;
    f.take(out);
    f.draw();
    f
}

impl Fixture {
    fn take(&mut self, out: Vec<Out>) {
        for out in out {
            match out {
                Out::Send(msg) => self.sent.push(msg),
                Out::Clipboard(text) => self.copied.push(text),
            }
        }
    }

    fn input(&mut self, input: Input) {
        let out = self.window.input(&mut self.replica, &input);
        self.take(out);
        self.draw();
    }

    fn key(&mut self, key: Key, ctrl: bool) {
        self.input(Input::Key {
            key,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
            repeat: false,
        });
    }

    fn press(&mut self, x: u16, y: u16) {
        self.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
    }

    fn wheel(&mut self, down: bool) {
        self.input(Input::Mouse {
            kind: if down {
                MouseKind::ScrollDown
            } else {
                MouseKind::ScrollUp
            },
            steps: 1,
            x: 10.5,
            y: 3.5,
            mods: Mods::default(),
        });
    }

    fn draw(&mut self) {
        self.window.draw(&self.replica, &mut self.grid);
    }

    /// The server's batch: these changes on top of the last.
    fn batch(&mut self, through: u64, changes: Vec<Change>) {
        let applied = self
            .replica
            .delta(Delta {
                epoch: 2,
                base: self.seq,
                seq: self.seq + 1,
                through,
                changes,
            })
            .unwrap()
            .unwrap();
        self.seq += 1;
        let out = self.window.applied(&mut self.replica, &applied);
        self.take(out);
        self.draw();
    }

    /// A splice of one line's text, which leaves the line count as it is.
    fn splice(&mut self, at: u64, remove: u64, insert: &str, by: u64) -> Change {
        self.revision += 1;
        Change::Splice {
            id: A,
            from: self.revision - 1,
            to: self.revision,
            at,
            remove,
            lines: self.replica.doc(A).unwrap().head.lines,
            insert: insert.into(),
            by,
        }
    }

    fn row(&self, y: u16) -> String {
        (0..self.grid.width())
            .map(|x| self.grid.cell(x, y).symbol.as_str().to_string())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// What the window shows on text row `n`, after the line numbers' five columns.
    fn shown(&self, n: u16) -> String {
        self.row(n + 1).chars().skip(5).collect()
    }

    fn acts(&self) -> Vec<&Act> {
        (self.sent.iter())
            .filter_map(|m| match m {
                ClientMsg::Act(act) => Some(act),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn the_tabs_and_lines_are_drawn_from_the_replica() {
    let f = fixture("alpha\nbeta\n");
    assert!(f.row(0).contains("a.txt"), "{}", f.row(0));
    assert!(f.row(0).contains("b.txt"), "{}", f.row(0));
    assert_eq!(f.shown(0), "alpha");
    assert_eq!(f.shown(1), "beta");
    assert!(f.row(7).contains("a.txt  Ln 1, Col 1"), "{}", f.row(7));
    let tabs: Vec<_> = (f.grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }))
        .map(|r| (r.label.clone(), r.state))
        .collect();
    assert_eq!(
        tabs,
        [
            (Some("a.txt".into()), region::SELECTED),
            (Some("b.txt".into()), 0)
        ]
    );
}

#[test]
fn a_typed_letter_shows_before_the_server_answers_and_stays_after() {
    let mut f = fixture("alpha\nbeta\n");
    f.key(Key::Char('x'), false);
    assert_eq!(f.shown(0), "xalpha", "shown at once");
    assert_eq!(f.window.pending(), 1);
    let act = f.acts()[0].clone();
    assert_eq!(act.revision, 1);
    assert_eq!(
        act.action,
        Action::Edit {
            at: 0,
            remove: 0,
            insert: "x".into()
        }
    );
    // A second letter before the first is confirmed goes after it.
    f.key(Key::Char('y'), false);
    assert_eq!(f.shown(0), "xyalpha");
    assert!(matches!(&f.acts()[1].action, Action::Edit { at: 1, .. }));
    let first = f.splice(0, 0, "x", 1);
    f.batch(1, vec![first]);
    assert_eq!(
        f.shown(0),
        "xyalpha",
        "no flicker when the first comes back"
    );
    let second = f.splice(1, 0, "y", 2);
    f.batch(2, vec![second]);
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.replica.doc(A).unwrap().line(0), Some("xyalpha"));
    assert!(f.row(7).contains("Col 3"), "{}", f.row(7));
}

#[test]
fn someone_elses_edit_first_moves_the_pending_one() {
    let mut f = fixture("alpha\nbeta\n");
    // The caret to the end of "beta".
    f.press(30, 2);
    f.key(Key::Char('!'), false);
    assert_eq!(f.shown(1), "beta!");
    // Another window put "> " at the top before this edit reached the server.
    let theirs = f.splice(0, 0, "> ", 0);
    f.batch(0, vec![theirs]);
    assert_eq!(f.shown(0), "> alpha");
    assert_eq!(f.shown(1), "beta!", "still shown, moved past theirs");
    // The server moved it the same way.
    let ours = f.splice(12, 0, "!", 1);
    f.batch(1, vec![ours]);
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.replica.doc(A).unwrap().line(1), Some("beta!"));
}

#[test]
fn an_overlapping_edit_stops_the_prediction_and_the_server_decides() {
    let mut f = fixture("alpha\n");
    f.key(Key::Delete, false);
    assert_eq!(f.shown(0), "lpha");
    let theirs = f.splice(0, 2, "AL", 0);
    f.batch(0, vec![theirs]);
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.shown(0), "ALpha", "what the server holds");
}

#[test]
fn the_wheel_scrolls_at_once_and_asks_for_lines_once_near_the_edge() {
    let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    // The first watch kept a screen either side of the view: lines 0..12 of six rows.
    assert_eq!(f.replica.doc(A).unwrap().held(), [Lines::new(0, 12)]);
    f.sent.clear();
    f.wheel(true);
    assert_eq!(f.shown(0), "line 3", "moved with no answer");
    assert!(f.sent.is_empty(), "still well inside what is held");
    f.wheel(true);
    let watches = |f: &Fixture| -> Vec<Watch> {
        (f.sent.iter())
            .filter_map(|m| match m {
                ClientMsg::Watch(w) => Some(w.clone()),
                _ => None,
            })
            .collect()
    };
    let asked = watches(&f);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].ranges, [Lines::new(0, 18)]);
    assert_eq!(asked[0].need, [Lines::new(12, 18)]);
    f.wheel(true);
    assert_eq!(
        watches(&f).len(),
        1,
        "nothing more while that is on its way"
    );
    assert_eq!(f.shown(0), "line 9");
    assert_eq!(f.shown(3), "…", "a line not here yet");
}

#[test]
fn a_press_on_a_tab_picks_it_and_on_its_cross_closes_it() {
    let mut f = fixture("alpha\n");
    f.sent.clear();
    let row = f.row(0);
    let b = row[..row.find("b.txt").unwrap()].chars().count() as u16;
    f.press(b + 1, 0);
    assert_eq!(f.window.active(), Some(B));
    let watched: Vec<_> = (f.sent.iter())
        .filter_map(|m| match m {
            ClientMsg::Watch(w) => Some((w.id, w.ranges.is_empty())),
            _ => None,
        })
        .collect();
    assert_eq!(watched, [(A, true), (B, false)], "A let go, B asked for");
    let cross = b + "b.txt".len() as u16 + 1;
    assert_eq!(f.window.hit(cross, 0), Some(Hit::Close(B)));
    f.press(cross, 0);
    let act = f.acts().last().copied().cloned().unwrap();
    assert_eq!((act.target, act.action), (B, Action::Close));
}

#[test]
fn copy_gives_the_selected_text_and_save_is_an_action() {
    let mut f = fixture("alpha\nbeta\n");
    f.key(Key::Char('a'), true);
    f.key(Key::Char('c'), true);
    assert_eq!(f.copied, ["alpha\nbeta\n"]);
    f.key(Key::Char('s'), true);
    assert_eq!(f.acts().last().unwrap().action, Action::Save);
}

/// Two panes side by side, each on its own document: the window watches both, a press in a
/// pane gives it the keyboard and its document the front tab, and a document no pane shows
/// any more is let go.
#[test]
fn panes_side_by_side_watch_both_documents() {
    let mut f = fixture("alpha\nbeta\n");
    f.sent.clear();
    f.window.panes.push(Pane::showing(Some(B)));
    let out = f.window.watch(&mut f.replica);
    f.take(out);
    f.draw();
    let watches = |f: &Fixture| -> Vec<(ObjectId, bool)> {
        (f.sent.iter())
            .filter_map(|m| match m {
                ClientMsg::Watch(w) => Some((w.id, w.ranges.is_empty())),
                _ => None,
            })
            .collect()
    };
    assert_eq!(watches(&f), [(B, false)], "B asked for, A still held");
    let layout = f.window.layout();
    assert_eq!(layout.panes.len(), 2);
    assert_eq!(layout.panes[0].w + layout.panes[1].w, 40);
    assert!(f.row(1).starts_with("  1  alpha"), "{}", f.row(1));
    let right = layout.panes[1];
    f.press(right.x + 6, right.y);
    assert_eq!((f.window.focus, f.window.active()), (1, Some(B)));
    let front: Vec<_> = (f.grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }) && r.state & region::SELECTED != 0)
        .filter_map(|r| r.label.clone())
        .collect();
    assert_eq!(front, ["b.txt"]);
    // The right pane shows A too: B is let go, A asked for no more than it holds.
    f.sent.clear();
    f.window.panes[1].doc = Some(A);
    let out = f.window.watch(&mut f.replica);
    f.take(out);
    assert_eq!(watches(&f), [(B, true)]);
}

/// A window holding lines `parts` of `text` as document A, each part a chunk of its own.
fn held_in(text: &str, parts: &[(u32, u32)]) -> Fixture {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let chunks = (parts.iter())
        .map(|&(first, end)| {
            let (from, to) = (starts[first as usize], starts[end as usize]);
            Chunk {
                first,
                start: from as u64,
                text: text[from..to].into(),
            }
        })
        .collect();
    let mut f = fixture("x\n");
    let applied = f
        .replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 2,
            objects: vec![
                Object::Shell(Shell {
                    revision: 2,
                    tabs: vec![tab(A, "a.txt", false)],
                    active: Some(A),
                    ..Shell::default()
                }),
                Object::Document {
                    id: A,
                    head: head(text, 1),
                    generation: 0,
                    chunks,
                },
            ],
            through: 0,
        })
        .unwrap();
    f.seq = 2;
    let out = f.window.applied(&mut f.replica, &applied);
    f.take(out);
    f.draw();
    f.sent.clear();
    f
}

/// Copy takes the selected text across the chunks it was sent in, and where lines of the
/// selection aren't held yet it asks for them and copies once they come, never copying
/// nothing in their place (Codex's batch 1 review, 11).
#[test]
fn copy_takes_text_across_chunks_and_waits_for_lines_not_held() {
    // Held in two chunks with no gap, inside what the window watches: copied at once.
    let short: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&short, &[(0, 5), (5, 10)]);
    f.key(Key::Char('a'), true);
    f.key(Key::Char('c'), true);
    assert_eq!(f.copied, [short.as_str()]);

    // Lines 12 on aren't held: they're asked for, and the copy waits for them.
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&text, &[(0, 5), (5, 12)]);
    f.key(Key::Char('a'), true);
    f.key(Key::Char('c'), true);
    assert!(f.copied.is_empty(), "not all of it is here: {:?}", f.copied);
    let watch = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("the missing lines asked for");
    assert_eq!(watch.need, [Lines::new(12, 61)]);
    let first_12: String = (0..12).map(|n| format!("line {n}\n")).collect();
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation: watch.generation,
            revision: 1,
            chunk: Chunk {
                first: 12,
                start: first_12.len() as u64,
                text: text[first_12.len()..].into(),
            },
        }],
    );
    assert_eq!(f.copied, [text], "copied once all of it came");

    // Both ends held and lines between them on their way: never an empty clipboard in their
    // place, and the copy once they come.
    let mut f = held_in(&short, &[(0, 4), (7, 10)]);
    f.window.panes[0].place((1, 0), false);
    f.window.panes[0].place((8, 2), true);
    f.key(Key::Char('c'), true);
    assert!(f.copied.is_empty(), "{:?}", f.copied);
    let generation = f.replica.doc(A).unwrap().generation;
    let at = |line: usize| short.match_indices('\n').nth(line - 1).unwrap().0 + 1;
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation,
            revision: 1,
            chunk: Chunk {
                first: 4,
                start: at(4) as u64,
                text: short[at(4)..at(7)].into(),
            },
        }],
    );
    assert_eq!(f.copied, [&short[at(1)..at(8) + 2]]);
}

/// A restart of the server feels like nothing happened: the window keeps the tab in front, its
/// scroll, caret and selection, found again by path since a new server gives new ids, and a
/// file renamed or deleted meanwhile is said where it was shown, not left a blank pane. It
/// started afresh, its caret at the top (batch 1's finding 2).
#[test]
fn a_window_keeps_its_place_by_path_when_the_server_restarts() {
    use crate::state::Client;
    use cellix_wire::ServerMsg;

    let text: String = (1..=100).map(|n| format!("line {n}\n")).collect();
    let start = |epoch| {
        ServerMsg::StateStart(Start {
            version: VERSION,
            epoch,
            kinds: Vec::new(),
        })
    };
    let snapshot = |epoch, seq, tabs: Vec<Tab>, docs: Vec<ObjectId>| {
        let mut objects = Vec::new();
        if !tabs.is_empty() {
            let active = tabs.first().map(|t| t.id);
            objects.push(Object::Shell(Shell {
                revision: 1,
                tabs,
                active,
                ..Shell::default()
            }));
        }
        for id in docs {
            objects.push(Object::Document {
                id,
                head: head(&text, 1),
                generation: 0,
                chunks: vec![Chunk {
                    first: 0,
                    start: 0,
                    text: text.clone(),
                }],
            });
        }
        ServerMsg::Snapshot(Snapshot {
            epoch,
            seq,
            objects,
            through: 0,
        })
    };
    let drawn = |client: &mut Client| {
        let mut grid = Grid::new(1, 1, TEXT);
        client.draw(&mut grid);
        (0..grid.height())
            .map(|y| {
                (0..grid.width())
                    .map(|x| grid.cell(x, y).symbol.clone())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    let shift = |key| Input::Key {
        key,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    };
    let watched = |out: &[Out]| -> Vec<(ObjectId, Vec<Lines>)> {
        (out.iter())
            .filter_map(|o| match o {
                Out::Send(ClientMsg::Watch(w)) if !w.ranges.is_empty() => {
                    Some((w.id, w.ranges.clone()))
                }
                _ => None,
            })
            .collect()
    };

    // On the first server: a.txt in front, b.txt beside it; the person goes down to line 46
    // and selects its first three letters.
    let mut client = Client::new((40, 8));
    client.take(start(2));
    client.take(snapshot(
        2,
        1,
        vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
        vec![A],
    ));
    for _ in 0..45 {
        client.input(&Input::Key {
            key: Key::Down,
            mods: Mods::default(),
            repeat: false,
        });
    }
    // The lines it stands on, as the server sends what's watched.
    client.take(snapshot(2, 2, vec![], vec![A]));
    for _ in 0..3 {
        client.input(&shift(Key::Right));
    }
    let before = client.window.panes[0].view();
    assert_eq!(before.caret, (45, 3));
    assert_eq!(before.anchor, Some((45, 0)));
    assert!(before.top > 30, "{before:?}");
    let rows = drawn(&mut client);
    let first = rows[1].clone();
    assert!(
        first.contains(&format!("line {}", before.top + 1)),
        "{rows:?}"
    );

    // The server restarts: new ids, the tabs in another order, b.txt the server's front.
    client.take(start(3));
    let out = client.take(snapshot(
        3,
        1,
        vec![tab(31, "b.txt", false), tab(30, "a.txt", false)],
        vec![],
    ));
    assert_eq!(client.window.active(), Some(30), "a.txt in front again");
    let asked = watched(&out);
    assert!(
        asked.iter().any(|(id, r)| *id == 30
            && r.iter()
                .any(|l| l.start <= before.top && before.top < l.end)),
        "its lines are asked for where it stood: {asked:?}"
    );
    client.take(snapshot(3, 2, vec![], vec![30]));
    assert_eq!(
        client.window.panes[0].view(),
        before,
        "scroll, caret and selection"
    );
    let rows = drawn(&mut client);
    assert_eq!(rows[1], first, "the same first line");
    assert!(rows.last().unwrap().contains("Ln 46, Col 4"), "{rows:?}");

    // Restarted again with a.txt gone: the pane says so, and so does the status row.
    client.take(start(4));
    client.take(snapshot(4, 1, vec![tab(41, "b.txt", false)], vec![]));
    let rows = drawn(&mut client).join("\n");
    assert!(rows.contains("a.txt"), "{rows}");
    assert!(rows.contains("renamed or deleted"), "{rows}");
}
